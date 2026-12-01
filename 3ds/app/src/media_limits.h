// Copyright: Anki 3DS contributors
// License: GNU AGPL, version 3 or later.

#pragma once

#define MEDIA_IMAGE_SLOTS 8
#define MEDIA_IMAGE_LIMIT (s_new_3ds ? MEDIA_IMAGE_SLOTS : 4)
#define MEDIA_IMAGE_MAX 256
#define MEDIA_FILE_MAX ((s_new_3ds ? 8u : 3u) * 1024u * 1024u)
#define MEDIA_PIXEL_MAX ((s_new_3ds ? 4u : 1u) * 1024u * 1024u)
#define AUDIO_PCM_BYTES ((s_new_3ds ? 1024 : 512) * 1024)
#define CARD_ATLAS_W (s_new_3ds ? 1024 : 512)
#define CARD_ATLAS_H CARD_ATLAS_W
#define MEDIA_PREFETCH_SLOTS 4
#define MEDIA_PREFETCH_LIMIT (s_new_3ds ? MEDIA_PREFETCH_SLOTS : 2)
#define UI_ANIM_SLOTS 4
#define UI_ANIM_LIMIT (s_new_3ds ? UI_ANIM_SLOTS : 1)
#define UI_ANIM_BUDGET ((s_new_3ds ? 6u : 1u) * 1024u * 1024u)
#define UI_ANIM_AVI_MAX ((s_new_3ds ? 8u : 3u) * 1024u * 1024u)
