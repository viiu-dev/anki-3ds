// Copyright: Anki 3DS contributors
// License: GNU AGPL, version 3 or later; http://www.gnu.org/licenses/agpl.html

#include "https_client.h"
#include <3ds.h>
#include <curl/curl.h>
#include <malloc.h>
#include <mbedtls/ssl.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <strings.h>
#include <stdlib.h>
#include <sys/socket.h>
#include "dns.h"

#define CA_FILE "sdmc:/3ds/anki-3ds/cacert.pem"
#define MAX_RESPONSE_BYTES (16u * 1024u * 1024u)
#define DNS_CACHE_MS (5u * 60u * 1000u)
#define HTTPS_SLOT_COUNT 5

struct ResponseBuffer {
    uint8_t *data;
    size_t size;
    size_t capacity;
    size_t io_bytes;
    uint64_t deadline;
    uint32_t io_timeout_ms;
    bool timed_out;
    curl_off_t last_download;
    curl_off_t last_upload;
    uint32_t sampled_heap_peak;
    FILE *file;
    const Anki3dsRequestOptions *options;
    Anki3dsHttpResponse *resp;
    curl_off_t content_length;
};

static CURL *g_easy[HTTPS_SLOT_COUNT];
static CURLM *g_multi[HTTPS_SLOT_COUNT];
static bool g_default_tls_records[HTTPS_SLOT_COUNT];

typedef struct {
    char host[256];
    char ip[16];
    uint64_t expires;
} DnsCacheEntry;

static DnsCacheEntry g_dns_cache[HTTPS_SLOT_COUNT][2];
static int g_dns_cache_next[HTTPS_SLOT_COUNT];

static void secure_zero(void *ptr, size_t len) {
    volatile unsigned char *p = (volatile unsigned char *)ptr;
    while (len--) *p++ = 0;
}

static bool has_ctl_or_space(const char *s, bool allow_space) {
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        if (*p < 0x20 || *p == 0x7f) return true;
        if (!allow_space && *p == ' ') return true;
    }
    return false;
}

int anki_3ds_wifi_connected(void) {
    u32 status = 0;
    if (R_FAILED(acInit())) {
        return osGetWifiStrength() != 0 ? 1 : 0;
    }
    Result result = ACU_GetStatus(&status);
    acExit();
    return (R_SUCCEEDED(result) && status == 3) ? 1 : 0;
}

int anki_3ds_random_bytes(uint8_t *out, size_t len) {
    if (!out || len == 0) return -1;
    return R_SUCCEEDED(PS_GenerateRandomBytes(out, len)) ? 0 : -1;
}

static CURLcode small_tls_records(CURL *curl, void *config, void *user) {
    (void)curl;
    (void)user;
    return mbedtls_ssl_conf_max_frag_len(config, MBEDTLS_SSL_MAX_FRAG_LEN_4096) == 0
        ? CURLE_OK : CURLE_SSL_CONNECT_ERROR;
}

static size_t header_cb(char *data, size_t size, size_t count, void *context) {
    if (size && count > SIZE_MAX / size) return 0;
    size_t bytes = size * count;
    struct ResponseBuffer *buf = context;
    Anki3dsHttpResponse *response = buf->resp;
    if (bytes >= 5 && !strncmp(data, "HTTP/", 5)) {
        response->server_time = 0;
        buf->content_length = -1;
        if (buf->size > 0) {
            buf->size = 0;
            if (buf->options && buf->options->write_body) {
                buf->options->write_body(buf->options->context, NULL, 0, 0);
            }
        }
    }
    if (bytes > 5 && bytes < 128 && !strncasecmp(data, "Date:", 5)) {
        char value[128];
        memcpy(value, data + 5, bytes - 5);
        value[bytes - 5] = 0;
        time_t date = curl_getdate(value, NULL);
        if (date > 0) response->server_time = (int64_t)date;
    }
    if (bytes > 15 && !strncasecmp(data, "Content-Length:", 15)) {
        size_t i = 15;
        while (i < bytes && (data[i] == ' ' || data[i] == '\t')) i++;
        size_t digits = 0;
        uint64_t length = 0;
        bool overflow = false;
        while (i < bytes && data[i] >= '0' && data[i] <= '9') {
            uint64_t digit = (uint64_t)(data[i] - '0');
            if (length > (UINT64_MAX - digit) / 10) {
                overflow = true;
            } else {
                length = length * 10 + digit;
            }
            digits++;
            i++;
        }
        while (i < bytes && (data[i] == ' ' || data[i] == '\t' || data[i] == '\r' || data[i] == '\n')) i++;
        if (digits > 0 && i == bytes && !overflow && length <= (uint64_t)INT64_MAX) {
            buf->content_length = (curl_off_t)length;
        } else {
            buf->content_length = -1;
        }
    }
    return bytes;
}

static size_t write_cb(char *ptr, size_t size, size_t nmemb, void *userdata) {
    if (size && nmemb > SIZE_MAX / size) return 0;
    size_t bytes = size * nmemb;
    struct ResponseBuffer *buf = (struct ResponseBuffer *)userdata;

    if (buf->file) {
        if (buf->size > buf->options->max_file_bytes
            || bytes > buf->options->max_file_bytes - buf->size) return 0;
        size_t written = fwrite(ptr, 1, bytes, buf->file);
        buf->size += written;
        return written;
    }
    if (bytes == 0) return 0;
    if (buf->options && buf->options->write_body) {
        size_t hint = (buf->content_length > 0 && (uint64_t)buf->content_length <= MAX_RESPONSE_BYTES)
            ? (size_t)buf->content_length
            : 0;
        if (buf->options->write_body(buf->options->context, (const uint8_t *)ptr, bytes, hint) != 0)
            return 0;
        buf->size += bytes;
        return bytes;
    }
    if (bytes > MAX_RESPONSE_BYTES - buf->size) return 0;
    if (buf->size + bytes > buf->capacity) {
        size_t need = buf->size + bytes;            /* safe: bytes <= MAX - size */
        size_t new_cap = buf->capacity ? buf->capacity : buf->io_bytes;
        if (buf->capacity == 0 && buf->content_length > 0
            && (uint64_t)buf->content_length <= MAX_RESPONSE_BYTES
            && (size_t)buf->content_length > new_cap) {
            new_cap = (size_t)buf->content_length;
        }
        while (new_cap < need) {
            if (new_cap > MAX_RESPONSE_BYTES / 2) { new_cap = MAX_RESPONSE_BYTES; break; }
            new_cap *= 2;
        }
        uint8_t *new_ptr = realloc(buf->data, new_cap);
        if (!new_ptr) return 0;
        buf->data = new_ptr;
        buf->capacity = new_cap;
    }

    memcpy(buf->data + buf->size, ptr, bytes);
    buf->size += bytes;
    return bytes;
}

static int xfer_cb(void *clientp, curl_off_t dltotal, curl_off_t dlnow, curl_off_t ultotal, curl_off_t ulnow) {
    struct ResponseBuffer *buf = (struct ResponseBuffer *)clientp;
    if (!buf || !buf->options) return 0;
    uint32_t heap = (uint32_t)mallinfo().uordblks;
    if (heap > buf->sampled_heap_peak) buf->sampled_heap_peak = heap;
    if (buf->options->cancelled && buf->options->cancelled(buf->options->context)) return 1;
    uint64_t done = (dlnow > 0 ? (uint64_t)dlnow : 0) + (ulnow > 0 ? (uint64_t)ulnow : 0);
    uint64_t total = (dltotal > 0 ? (uint64_t)dltotal : 0) + (ultotal > 0 ? (uint64_t)ultotal : 0);
    if (buf->options->progress && buf->options->progress(buf->options->context, done, total)) return 1;
    if (dlnow != buf->last_download || ulnow != buf->last_upload) {
        buf->last_download = dlnow;
        buf->last_upload = ulnow;
        buf->deadline = osGetTime() + buf->io_timeout_ms;
    }
    if (osGetTime() >= buf->deadline) {
        buf->timed_out = true;
        return 1;
    }
    return 0;
}

static bool dns_cancel(void *context) {
    const Anki3dsRequestOptions *options = context;
    return options->cancelled && options->cancelled(options->context);
}

static void dns_cache_clear(void) {
    memset(g_dns_cache, 0, sizeof(g_dns_cache));
    memset(g_dns_cache_next, 0, sizeof(g_dns_cache_next));
}

static void slot_teardown(int slot) {
    if (g_multi[slot]) { curl_multi_cleanup(g_multi[slot]); g_multi[slot] = NULL; }
    if (g_easy[slot])  { curl_easy_cleanup(g_easy[slot]);  g_easy[slot]  = NULL; }
}

static bool is_transient(int code) {
    return code == CURLE_COULDNT_CONNECT || code == CURLE_OPERATION_TIMEDOUT ||
           code == CURLE_SSL_CONNECT_ERROR || code == CURLE_GOT_NOTHING ||
           code == CURLE_SEND_ERROR || code == CURLE_RECV_ERROR;
}

static void dns_cache_forget(int slot, const char *host) {
    for (int i = 0; i < 2; i++) {
        if (g_dns_cache[slot][i].host[0] && strcmp(g_dns_cache[slot][i].host, host) == 0) {
            g_dns_cache[slot][i].host[0] = '\0';
            g_dns_cache[slot][i].ip[0] = '\0';
            g_dns_cache[slot][i].expires = 0;
        }
    }
}

static const char *dns_cache_lookup(int slot, const char *host) {
    uint64_t now = osGetTime();
    for (int i = 0; i < 2; i++) {
        if (g_dns_cache[slot][i].host[0] && g_dns_cache[slot][i].expires > now
            && strcmp(g_dns_cache[slot][i].host, host) == 0) {
            return g_dns_cache[slot][i].ip;
        }
    }
    return NULL;
}

static void dns_cache_store(int slot, const char *host, const char *ip) {
    if (strlen(host) >= sizeof(g_dns_cache[0][0].host)
        || strlen(ip) >= sizeof(g_dns_cache[0][0].ip)) {
        return;
    }
    DnsCacheEntry *entry = &g_dns_cache[slot][g_dns_cache_next[slot]];
    g_dns_cache_next[slot] = (g_dns_cache_next[slot] + 1) % 2;
    snprintf(entry->host, sizeof(entry->host), "%s", host);
    snprintf(entry->ip, sizeof(entry->ip), "%s", ip);
    entry->expires = osGetTime() + DNS_CACHE_MS;
}

int anki_3ds_https_global_init(void) {
    return (int)curl_global_init(CURL_GLOBAL_DEFAULT);
}

void anki_3ds_https_cleanup(void) {
    for (int slot = 0; slot < HTTPS_SLOT_COUNT; slot++) {
        slot_teardown(slot);
    }
    dns_cache_clear();
}

static int request_with_ip(
    int slot,
    bool is_get,
    bool new_3ds,
    const char *host,
    const char *ip,
    const char *path,
    const char *header_anki_sync,
    const char *accept_header,
    const uint8_t *body,
    size_t body_len,
    uint32_t timeout_ms,
    uint32_t connect_timeout_ms,
    const Anki3dsRequestOptions *options,
    Anki3dsHttpResponse *out_resp
) {
    if (!host[0] || !path[0] || path[0] != '/' || options->port == 0 || options->port > 65535
        || !options->ca_file || !options->ca_file[0]
        || has_ctl_or_space(host, false) || has_ctl_or_space(path, false)
        || strchr(host, '@') || strchr(host, '/') || strchr(host, ':')) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "invalid request target");
        return -1;
    }
    if (header_anki_sync && has_ctl_or_space(header_anki_sync, true)) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "invalid sync header");
        return -1;
    }
    if (accept_header && has_ctl_or_space(accept_header, true)) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "invalid accept header");
        return -1;
    }

    if (!g_easy[slot]) {
        g_easy[slot] = curl_easy_init();
        if (!g_easy[slot]) {
            snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "curl_easy_init failed");
            return -3;
        }
    } else {
        curl_easy_reset(g_easy[slot]);
    }
    CURL *easy = g_easy[slot];

    char url[512];
    int url_len = snprintf(url, sizeof(url), "https://%s:%u%s", host, (unsigned)options->port, path);
    if (url_len < 0 || (size_t)url_len >= sizeof(url)) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "request URL too long");
        return -1;
    }

    char mapping[300];
    int map_len = snprintf(mapping, sizeof(mapping), "%s:%u:%s", host, (unsigned)options->port, ip);
    if (map_len < 0 || (size_t)map_len >= sizeof(mapping)) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "DNS resolve mapping too long");
        return -1;
    }

    struct curl_slist *resolve = curl_slist_append(NULL, mapping);
    if (!resolve) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "out of memory");
        return -4;
    }
    struct curl_slist *headers = NULL;
    if (is_get) {
        if (accept_header && accept_header[0]) {
            char accept_line[256];
            int alen = snprintf(accept_line, sizeof(accept_line), "Accept: %s", accept_header);
            if (alen < 0 || (size_t)alen >= sizeof(accept_line)) {
                curl_slist_free_all(resolve);
                snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "accept header too long");
                return -1;
            }
            headers = curl_slist_append(NULL, accept_line);
            if (!headers) {
                curl_slist_free_all(resolve);
                snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "out of memory");
                return -4;
            }
        }
    } else {
        headers = curl_slist_append(NULL, "Content-Type: application/octet-stream");
        if (!headers) {
            curl_slist_free_all(resolve);
            snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "out of memory");
            return -4;
        }
    }
    if (!is_get && header_anki_sync && header_anki_sync[0]) {
        char sync_hdr_line[1024];
        int hdr_len = snprintf(sync_hdr_line, sizeof(sync_hdr_line), "anki-sync: %s", header_anki_sync);
        if (hdr_len < 0 || (size_t)hdr_len >= sizeof(sync_hdr_line)) {
            secure_zero(sync_hdr_line, sizeof(sync_hdr_line));
            curl_slist_free_all(headers);
            curl_slist_free_all(resolve);
            snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "sync header too long");
            return -1;
        }
        struct curl_slist *next_headers = curl_slist_append(headers, sync_hdr_line);
        secure_zero(sync_hdr_line, sizeof(sync_hdr_line));
        if (!next_headers) {
            curl_slist_free_all(headers);
            curl_slist_free_all(resolve);
            snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "out of memory");
            return -4;
        }
        headers = next_headers;
    }

    struct ResponseBuffer rx_buf = {0};
    rx_buf.io_bytes = new_3ds ? 64 * 1024 : 16 * 1024;
    if (!new_3ds && !g_default_tls_records[slot])
        curl_easy_setopt(easy, CURLOPT_SSL_CTX_FUNCTION, small_tls_records);
    rx_buf.options = options;
    rx_buf.resp = out_resp;
    rx_buf.content_length = -1;
    rx_buf.io_timeout_ms = timeout_ms;
    rx_buf.deadline = osGetTime() + (uint64_t)timeout_ms;

    FILE *upload = NULL;
    if (options->upload_file) {
        upload = fopen(options->upload_file, "rb");
        if (!upload) {
            curl_slist_free_all(headers);
            curl_slist_free_all(resolve);
            return -4;
        }
        long upload_size = -1;
        if (fseek(upload, 0, SEEK_END) == 0) {
            upload_size = ftell(upload);
        }
        if (upload_size < 0) {
            fclose(upload);
            curl_slist_free_all(headers);
            curl_slist_free_all(resolve);
            snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "cannot determine upload size");
            return -4;
        }
        body_len = (size_t)upload_size;
        if (body_len > options->max_file_bytes) {
            fclose(upload);
            curl_slist_free_all(headers);
            curl_slist_free_all(resolve);
            snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "compressed upload exceeds protocol limit");
            return -4;
        }
        rewind(upload);
    }
    if (options->download_file) {
        rx_buf.file = fopen(options->download_file, "wb");
        if (!rx_buf.file) {
            if (upload) fclose(upload);
            curl_slist_free_all(headers);
            curl_slist_free_all(resolve);
            return -4;
        }
    }

    if (curl_easy_setopt(easy, CURLOPT_URL, url) != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_PROTOCOLS_STR, "https") != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_REDIR_PROTOCOLS_STR, "https") != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_FOLLOWLOCATION, 0L) != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_UNRESTRICTED_AUTH, 0L) != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_SSLVERSION, (long)CURL_SSLVERSION_TLSv1_2) != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_SSL_VERIFYPEER, 1L) != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_SSL_VERIFYHOST, 2L) != CURLE_OK
        || curl_easy_setopt(easy, CURLOPT_CAINFO, options->ca_file) != CURLE_OK) {
        if (upload) fclose(upload);
        if (rx_buf.file) fclose(rx_buf.file);
        curl_slist_free_all(headers);
        curl_slist_free_all(resolve);
        slot_teardown(slot);
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "TLS configuration failed");
        return -3;
    }
    curl_easy_setopt(easy, CURLOPT_HEADERFUNCTION, header_cb);
    curl_easy_setopt(easy, CURLOPT_HEADERDATA, &rx_buf);
    curl_easy_setopt(easy, CURLOPT_RESOLVE, resolve);
    curl_easy_setopt(easy, CURLOPT_HTTP_VERSION, (long)CURL_HTTP_VERSION_1_1);
    curl_easy_setopt(easy, CURLOPT_SSL_SESSIONID_CACHE, 1L);
    curl_easy_setopt(easy, CURLOPT_CONNECTTIMEOUT_MS, (long)connect_timeout_ms);
    curl_easy_setopt(easy, CURLOPT_TIMEOUT_MS, 0L);
    curl_easy_setopt(easy, CURLOPT_NOSIGNAL, 1L);
    curl_easy_setopt(easy, CURLOPT_BUFFERSIZE, (long)rx_buf.io_bytes);
    curl_easy_setopt(easy, CURLOPT_UPLOAD_BUFFERSIZE, (long)rx_buf.io_bytes);
    curl_easy_setopt(easy, CURLOPT_TCP_NODELAY, 1L);
    curl_easy_setopt(easy, CURLOPT_TCP_KEEPALIVE, 1L);
    curl_easy_setopt(easy, CURLOPT_TCP_KEEPIDLE, 30L);
    curl_easy_setopt(easy, CURLOPT_TCP_KEEPINTVL, 15L);
    curl_easy_setopt(easy, CURLOPT_FRESH_CONNECT, 0L);
    curl_easy_setopt(easy, CURLOPT_FORBID_REUSE, 0L);
    curl_easy_setopt(easy, CURLOPT_MAXCONNECTS, 1L);
    curl_easy_setopt(easy, CURLOPT_MAXAGE_CONN, 20L);
    curl_easy_setopt(easy, CURLOPT_WRITEFUNCTION, write_cb);
    curl_easy_setopt(easy, CURLOPT_WRITEDATA, &rx_buf);
    curl_easy_setopt(easy, CURLOPT_NOPROGRESS, 0L);
    curl_easy_setopt(easy, CURLOPT_XFERINFOFUNCTION, xfer_cb);
    curl_easy_setopt(easy, CURLOPT_XFERINFODATA, &rx_buf);
    curl_easy_setopt(easy, CURLOPT_HTTPHEADER, headers);
    curl_easy_setopt(easy, CURLOPT_USERAGENT, "Anki3DS/1.1");

    if (is_get) {
        curl_easy_setopt(easy, CURLOPT_HTTPGET, 1L);
    } else if (upload) {
        curl_easy_setopt(easy, CURLOPT_POST, 1L);
        curl_easy_setopt(easy, CURLOPT_READDATA, upload);
        curl_easy_setopt(easy, CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)body_len);
    } else if (body && body_len > 0) {
        curl_easy_setopt(easy, CURLOPT_POST, 1L);
        curl_easy_setopt(easy, CURLOPT_POSTFIELDS, (const char *)body);
        curl_easy_setopt(easy, CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)body_len);
    } else {
        curl_easy_setopt(easy, CURLOPT_POST, 1L);
        curl_easy_setopt(easy, CURLOPT_POSTFIELDSIZE_LARGE, (curl_off_t)0);
    }

    char errbuf[CURL_ERROR_SIZE] = {0};
    curl_easy_setopt(easy, CURLOPT_ERRORBUFFER, errbuf);

    CURLcode code = CURLE_OK;
    if (options->cancelled && options->cancelled(options->context)) {
        code = CURLE_ABORTED_BY_CALLBACK;
        snprintf(errbuf, sizeof(errbuf), "sync cancelled");
    } else {
        if (!g_multi[slot]) {
            g_multi[slot] = curl_multi_init();
        }
        CURLM *multi = g_multi[slot];
        if (!multi) {
            code = CURLE_FAILED_INIT;
            snprintf(errbuf, sizeof(errbuf), "curl_multi_init failed");
        } else if (curl_multi_add_handle(multi, easy) != CURLM_OK) {
            code = CURLE_FAILED_INIT;
            snprintf(errbuf, sizeof(errbuf), "curl_multi_add_handle failed");
        } else {
            int running = 0;
            do {
                if (curl_multi_perform(multi, &running) != CURLM_OK) {
                    code = CURLE_FAILED_INIT;
                    snprintf(errbuf, sizeof(errbuf), "curl_multi_perform failed");
                    break;
                }
                if (!running) break;
                if (options->cancelled && options->cancelled(options->context)) {
                    code = CURLE_ABORTED_BY_CALLBACK;
                    snprintf(errbuf, sizeof(errbuf), "sync cancelled");
                    break;
                }
                int numfds = 0;
                curl_multi_poll(multi, NULL, 0, 100, &numfds);
            } while (1);
            int queued = 0;
            CURLMsg *message;
            while ((message = curl_multi_info_read(multi, &queued))) {
                if (message->msg == CURLMSG_DONE) {
                    code = message->data.result;
                }
            }
            curl_multi_remove_handle(multi, easy);
        }
    }
    curl_off_t tcp_us = 0, tls_us = 0, first_byte_us = 0;
    curl_easy_getinfo(easy, CURLINFO_CONNECT_TIME_T, &tcp_us);
    curl_easy_getinfo(easy, CURLINFO_APPCONNECT_TIME_T, &tls_us);
    curl_easy_getinfo(easy, CURLINFO_STARTTRANSFER_TIME_T, &first_byte_us);
    out_resp->tcp_ms = tcp_us > 0 ? (uint64_t)tcp_us / 1000 : 0;
    out_resp->tls_ms = tls_us > tcp_us ? (uint64_t)(tls_us - tcp_us) / 1000 : 0;
    out_resp->first_byte_ms = first_byte_us > 0 ? (uint64_t)first_byte_us / 1000 : 0;
    if (rx_buf.timed_out) {
        code = CURLE_OPERATION_TIMEDOUT;
        snprintf(errbuf, sizeof(errbuf), "sync I/O timeout");
    }
    out_resp->curl_code = (int)code;

    long http_code = 0;
    curl_easy_getinfo(easy, CURLINFO_RESPONSE_CODE, &http_code);
    out_resp->http_status = (int)http_code;

    char *redirect_url = NULL;
    curl_easy_getinfo(easy, CURLINFO_REDIRECT_URL, &redirect_url);
    if (redirect_url) {
        int rlen = snprintf(out_resp->redirect_url, sizeof(out_resp->redirect_url), "%s", redirect_url);
        if (rlen < 0 || (size_t)rlen >= sizeof(out_resp->redirect_url)) {
            out_resp->redirect_url[0] = '\0';
        }
    }

    if (code != CURLE_OK) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "%s",
            errbuf[0] ? errbuf : curl_easy_strerror(code));
    }

    out_resp->response_body = rx_buf.data;
    out_resp->response_body_len = rx_buf.file ? 0 : rx_buf.size;
    out_resp->response_capacity_peak = rx_buf.capacity;
    out_resp->sampled_heap_peak = rx_buf.sampled_heap_peak;

    if (upload) fclose(upload);
    if (rx_buf.file) {
        int flush_result = fflush(rx_buf.file);
        int close_result = fclose(rx_buf.file);
        if (flush_result != 0 || close_result != 0) {
            if (code == CURLE_OK) {
                code = CURLE_WRITE_ERROR;
                out_resp->curl_code = code;
            }
        }
    }
    curl_slist_free_all(headers);
    curl_slist_free_all(resolve);
    if (code != CURLE_OK) {
        slot_teardown(slot);
    }
    return (code == CURLE_OK) ? 0 : (int)code;
}

static int https_request_internal(
    int slot,
    bool is_get,
    const char *host,
    const char *path,
    const char *header_anki_sync,
    const char *accept_header,
    const uint8_t *body,
    size_t body_len,
    uint32_t timeout_ms,
    uint32_t connect_timeout_ms,
    const Anki3dsRequestOptions *options,
    Anki3dsHttpResponse *out_resp
) {
    if (!out_resp || !host || !path) return -1;
    memset(out_resp, 0, sizeof(*out_resp));
    if (!options) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "missing request options");
        return -1;
    }
    if (slot < 0 || slot >= HTTPS_SLOT_COUNT) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "invalid transport slot");
        return -1;
    }
    if (options->cancelled && options->cancelled(options->context)) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "sync cancelled");
        return CURLE_ABORTED_BY_CALLBACK;
    }

    bool allow_override = false;
#ifdef ANKI_3DS_EMULATOR
    allow_override = true;
#endif
    if (!allow_override && !anki_3ds_wifi_connected()) {
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "Wi-Fi is disabled or disconnected");
        return -5;
    }
    uint64_t started = osGetTime();
    char ip[16] = {0};
    const char *cached = dns_cache_lookup(slot, host);
    int dns_rc = 0;
    if (cached) {
        snprintf(ip, sizeof(ip), "%s", cached);
    } else {
        char dns_error[160] = {0};
        dns_rc = probe_dns_with_context(host, ip, dns_error, dns_cancel, (void *)options, allow_override);
        if (dns_rc == 0) dns_cache_store(slot, host, ip);
    }
    out_resp->dns_ms = osGetTime() - started;
    if (dns_rc != 0) {
        out_resp->total_ms = out_resp->dns_ms;
        snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "DNS failed");
        return -2;
    }

    bool new_3ds = false;
    if (R_FAILED(APT_CheckNew3DS(&new_3ds))) new_3ds = false;
    int result = 0;
    const uint32_t backoff_ms[] = {0, 250, 750, 1500};
    int max_attempts = is_get ? 2 : 4;
    for (int attempt = 0; attempt < max_attempts; attempt++) {
        if (attempt > 0) {
            if (options->upload_file == NULL && options->download_file != NULL) {
                FILE *f = fopen(options->download_file, "wb"); if (f) fclose(f);
            }
            if (options->write_body) {
                options->write_body(options->context, NULL, 0, 0);
            }
            anki_3ds_http_response_free(out_resp);
            memset(out_resp, 0, sizeof(*out_resp));
            slot_teardown(slot);
            dns_cache_forget(slot, host);
            for (uint32_t waited = 0; waited < backoff_ms[attempt]; waited += 50) {
                if (options->cancelled && options->cancelled(options->context)) {
                    snprintf(out_resp->error_msg, sizeof(out_resp->error_msg), "sync cancelled");
                    out_resp->total_ms = osGetTime() - started;
                    return CURLE_ABORTED_BY_CALLBACK;
                }
                svcSleepThread(50LL * 1000000LL);
            }
            char dns_error[160] = {0};
            if (probe_dns_with_context(host, ip, dns_error, dns_cancel, (void *)options, allow_override) != 0)
                continue;
            dns_cache_store(slot, host, ip);
        }
        result = request_with_ip(slot, is_get, new_3ds, host, ip, path, header_anki_sync, accept_header,
                                 body, body_len, timeout_ms, connect_timeout_ms, options, out_resp);
        if (result == CURLE_SSL_CONNECT_ERROR && !new_3ds && !g_default_tls_records[slot]) {
            g_default_tls_records[slot] = true;
            continue;
        }
        if (result == 0 || !is_transient(result) || out_resp->http_status != 0) break;
    }
    out_resp->total_ms = osGetTime() - started;
    return result;
}

int anki_3ds_https_post(
    int slot,
    const char *host,
    const char *path,
    const char *header_anki_sync,
    const uint8_t *body,
    size_t body_len,
    uint32_t timeout_ms,
    uint32_t connect_timeout_ms,
    const Anki3dsRequestOptions *options,
    Anki3dsHttpResponse *out_resp
) {
    return https_request_internal(
        slot, false, host, path, header_anki_sync, NULL, body, body_len,
        timeout_ms, connect_timeout_ms, options, out_resp
    );
}

int anki_3ds_https_get(
    int slot,
    const char *host,
    const char *path,
    const char *accept_header,
    uint32_t timeout_ms,
    uint32_t connect_timeout_ms,
    const Anki3dsRequestOptions *options,
    Anki3dsHttpResponse *out_resp
) {
    return https_request_internal(
        slot, true, host, path, NULL, accept_header, NULL, 0,
        timeout_ms, connect_timeout_ms, options, out_resp
    );
}

void anki_3ds_http_response_free(Anki3dsHttpResponse *resp) {
    if (resp && resp->response_body) {
        free(resp->response_body);
        resp->response_body = NULL;
        resp->response_body_len = 0;
    }
}

uint32_t anki_3ds_transport_heap_used(void) { return (uint32_t)mallinfo().uordblks; }
