// Copyright: Anki 3DS contributors
// License: GNU AGPL, version 3 or later; http://www.gnu.org/licenses/agpl.html

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub is_new_3ds: bool,
    pub sqlite_cache_kb: u32,
    pub sqlite_soft_heap_bytes: usize,
    pub image_slots: usize,
    pub image_prefetch_slots: usize,
    pub prefetch_queue_depth: usize,
    pub media_file_max_bytes: usize,
    pub media_pixel_max: usize,
    pub media_svg_max_bytes: usize,
    pub anim_slots: usize,
    pub anim_max_dim: usize,
    pub anim_budget_bytes: usize,
    pub anim_avi_max_bytes: usize,
    pub audio_pcm_bytes: usize,
    pub audio_prefetch_pcm_bytes: usize,
    pub atlas_width: usize,
    pub atlas_height: usize,
    pub max_media_connections: usize,
}

impl Profile {
    pub const fn for_console(is_new_3ds: bool) -> Self {
        if is_new_3ds {
            Self {
                is_new_3ds: true,
                sqlite_cache_kb: 8 * 1024,
                sqlite_soft_heap_bytes: 16 * 1024 * 1024,
                image_slots: 8,
                image_prefetch_slots: 2,
                prefetch_queue_depth: 6,
                media_file_max_bytes: 8 * 1024 * 1024,
                media_pixel_max: 4 * 1024 * 1024,
                media_svg_max_bytes: 2 * 1024 * 1024,
                anim_slots: 4,
                anim_max_dim: 256,
                anim_budget_bytes: 6 * 1024 * 1024,
                anim_avi_max_bytes: 8 * 1024 * 1024,
                audio_pcm_bytes: 1024 * 1024,
                audio_prefetch_pcm_bytes: 256 * 1024,
                atlas_width: 1024,
                atlas_height: 1024,
                max_media_connections: 4,
            }
        } else {
            Self {
                is_new_3ds: false,
                sqlite_cache_kb: 2 * 1024,
                sqlite_soft_heap_bytes: 4 * 1024 * 1024,
                image_slots: 4,
                image_prefetch_slots: 1,
                prefetch_queue_depth: 2,
                media_file_max_bytes: 3 * 1024 * 1024,
                media_pixel_max: 2 * 1024 * 1024,
                media_svg_max_bytes: 1024 * 1024,
                anim_slots: 2,
                anim_max_dim: 192,
                anim_budget_bytes: 2 * 1024 * 1024,
                anim_avi_max_bytes: 3 * 1024 * 1024,
                audio_pcm_bytes: 512 * 1024,
                audio_prefetch_pcm_bytes: 128 * 1024,
                atlas_width: 512,
                atlas_height: 1024,
                max_media_connections: 1,
            }
        }
    }

    pub const fn model_name(&self) -> &'static str {
        if self.is_new_3ds {
            "new3ds"
        } else {
            "old3ds"
        }
    }

    pub fn effective_media_connections(&self, requested: usize) -> usize {
        requested.clamp(1, self.max_media_connections)
    }
}

static IS_NEW_3DS: AtomicBool = AtomicBool::new(false);

pub fn init(is_new_3ds: bool) -> Profile {
    IS_NEW_3DS.store(is_new_3ds, Ordering::Release);
    let prof = Profile::for_console(is_new_3ds);
    #[cfg(target_os = "horizon")]
    {
        anki_3ds_sync_transport::set_low_memory_mode(!is_new_3ds);
    }
    prof
}

pub fn profile() -> Profile {
    Profile::for_console(IS_NEW_3DS.load(Ordering::Acquire))
}

#[cfg(target_os = "horizon")]
pub fn lower_background_thread_priority(delta: i32) {
    const CUR_THREAD_HANDLE: u32 = 0xFFFF_8000;
    extern "C" {
        fn svcGetThreadPriority(out: *mut i32, handle: u32) -> i32;
        fn svcSetThreadPriority(handle: u32, prio: i32) -> i32;
    }
    let mut current: i32 = 0x30;
    unsafe {
        if svcGetThreadPriority(&mut current, CUR_THREAD_HANDLE) >= 0 {
            let target = current.saturating_add(delta.max(1)).clamp(0x18, 0x3E);
            let _ = svcSetThreadPriority(CUR_THREAD_HANDLE, target);
        }
    }
}

#[cfg(not(target_os = "horizon"))]
pub fn lower_background_thread_priority(_delta: i32) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old3ds_profile_scales_down_all_memory_budgets() {
        let old = Profile::for_console(false);
        let new = Profile::for_console(true);

        assert!(!old.is_new_3ds);
        assert!(new.is_new_3ds);
        assert_eq!(old.model_name(), "old3ds");
        assert_eq!(new.model_name(), "new3ds");

        assert!(old.sqlite_cache_kb < new.sqlite_cache_kb);
        assert!(old.sqlite_soft_heap_bytes < new.sqlite_soft_heap_bytes);
        assert!(old.image_slots < new.image_slots);
        assert!(old.image_prefetch_slots < new.image_prefetch_slots);
        assert!(old.prefetch_queue_depth < new.prefetch_queue_depth);
        assert!(old.media_file_max_bytes < new.media_file_max_bytes);
        assert!(old.anim_slots < new.anim_slots);
        assert!(old.anim_budget_bytes < new.anim_budget_bytes);
        assert!(old.audio_pcm_bytes < new.audio_pcm_bytes);
        assert!(old.audio_prefetch_pcm_bytes < new.audio_prefetch_pcm_bytes);
        assert!(old.atlas_width * old.atlas_height < new.atlas_width * new.atlas_height);
        assert_eq!(old.effective_media_connections(4), 1);
        assert_eq!(new.effective_media_connections(4), 4);
        assert_eq!(old.effective_media_connections(0), 1);
    }

    #[test]
    fn old3ds_static_and_cache_budget_fits_comfortably_within_64mb() {
        let old = Profile::for_console(false);
        let atlas_ram_and_tex = old.atlas_width * old.atlas_height * 4 * 2;
        let image_tex_peak = old.image_slots * 256 * 256 * 4;
        let total_budget = old.sqlite_soft_heap_bytes
            + atlas_ram_and_tex
            + image_tex_peak
            + old.anim_budget_bytes
            + old.audio_pcm_bytes
            + old.audio_prefetch_pcm_bytes;
        assert!(
            total_budget <= 16 * 1024 * 1024,
            "Old 3DS core cache budget too large: {total_budget}"
        );
    }
}
