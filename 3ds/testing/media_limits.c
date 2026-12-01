// Copyright: Anki 3DS contributors
// License: GNU AGPL, version 3 or later.

#include <assert.h>
#include <stddef.h>
#include <stdbool.h>
#include "../app/src/media_limits.h"

static void check_limits(bool s_new_3ds) {
    size_t image_bytes = MEDIA_IMAGE_MAX * MEDIA_IMAGE_MAX * 4u;
    size_t cache_bytes = image_bytes * (MEDIA_IMAGE_LIMIT + MEDIA_PREFETCH_LIMIT)
        + CARD_ATLAS_W * CARD_ATLAS_H * 4u + AUDIO_PCM_BYTES * 2u + UI_ANIM_BUDGET;
    assert(MEDIA_IMAGE_LIMIT <= MEDIA_IMAGE_SLOTS);
    assert(MEDIA_PREFETCH_LIMIT <= MEDIA_PREFETCH_SLOTS);
    assert(UI_ANIM_LIMIT <= UI_ANIM_SLOTS);
    assert(cache_bytes <= (s_new_3ds ? 15u : 5u) * 1024 * 1024);
    assert(MEDIA_PIXEL_MAX == (s_new_3ds ? 4u : 1u) * 1024 * 1024);
    assert(MEDIA_FILE_MAX == (s_new_3ds ? 8u : 3u) * 1024 * 1024);
}

int main(void) {
    check_limits(false);
    check_limits(true);
    return 0;
}
