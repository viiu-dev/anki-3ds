// Copyright: Anki 3DS contributors
// License: GNU AGPL, version 3 or later; http://www.gnu.org/licenses/agpl.html

use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::CString;
use std::os::raw::c_char;
use std::os::raw::c_int;
use std::os::raw::c_void;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;

use super::i18n::tr;
use super::review_text::Block;
use super::review_text::BoxStyle;
use super::review_text::Cell;
use super::review_text::DiffClass;
use super::review_text::Inline;
use super::review_text::PitchMarker;
use super::review_text::Style;
use super::review_text::TextAlign;

pub const TOP_WIDTH: f32 = 400.0;
pub const TOP_HEIGHT: f32 = 240.0;
pub const BOTTOM_WIDTH: f32 = 320.0;
pub const CARD_WIDTH: f32 = 380.0;

const CARD_TEXT_SCALE: f32 = 0.55;
const CARD_LINE_HEIGHT: f32 = 19.0;
// Furigana is deliberately larger than the usual ~60% of the base size so
// readings stay legible at the 3DS's small bitmap glyph sizes.
const CARD_RUBY_SCALE: f32 = 0.55;
const CARD_RUBY_HEIGHT: f32 = 10.0;
const CARD_BLOCK_GAP: f32 = 4.0;
const CARD_SECTION_GAP: f32 = 5.0;
const CARD_LIST_GAP: f32 = 2.0;
const CARD_Y_PADDING: f32 = 8.0;
const CARD_RULE_HEIGHT: f32 = 12.0;
// Keep CJK glyphs comfortably inside their line box. The bundled font has
// slightly taller ink than the system bitmap font, especially below the
// baseline for kana such as く.
const CARD_CJK_SCALE: f32 = 1.10;
const CARD_HEADWORD_SCALE: f32 = 1.30;
const CARD_HEADWORD_MAX_CHARS: usize = 28;
const CARD_PITCH_HEIGHT: f32 = 6.0;
const CARD_PITCH_GAP: f32 = 4.0;
const CARD_RUBY_MIN_GAP: f32 = 3.0;

// Bundled SIL OFL font, so users never need to copy cjk.bcfnt to their SD
// card. The renderer rasterizes only visible glyphs into a small atlas.
const CARD_FONT: &[u8] = include_bytes!("../resources/NotoSansJP.ttf");
const FALLBACK_FONT: &[u8] = include_bytes!("../resources/NotoSans-Latin-Cyrillic.ttf");

#[inline]
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24)
}

pub use super::theme::Theme;

#[inline]
fn theme() -> Theme {
    super::theme::current()
}

extern "C" {
    fn ui_keyboard(
        hint: *const c_char,
        initial: *const c_char,
        output: *mut c_char,
        capacity: usize,
        secret: bool,
        cancel: *const c_char,
        accept: *const c_char,
    ) -> c_int;
    fn ui_init(
        font_data: *const c_void,
        font_size: usize,
        fallback_data: *const c_void,
        fallback_size: usize,
        new_3ds: bool,
    ) -> bool;
    fn ui_set_theme(theme: *const Theme);
    fn ui_wifi_connected() -> bool;
    fn ui_wifi_connected_now() -> bool;
    fn ui_fini();
    fn ui_lower_worker_priority();
    fn ui_media_image_limit() -> c_int;
    fn ui_frame_begin();
    fn ui_frame_end();
    fn ui_target_top(bg_color: u32);
    fn ui_target_bottom(bg_color: u32);

    fn ui_draw_rect(x: f32, y: f32, w: f32, h: f32, color: u32);
    fn ui_draw_rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32);
    fn ui_draw_line(x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: u32);

    fn ui_draw_text(x: f32, y: f32, scale: f32, color: u32, str: *const c_char);
    fn ui_draw_text_centered(x_center: f32, y: f32, scale: f32, color: u32, str: *const c_char);
    fn ui_draw_text_right(x_right: f32, y: f32, scale: f32, color: u32, str: *const c_char);
    fn ui_get_text_width(scale: f32, str: *const c_char) -> f32;
    fn ui_draw_card_text(
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        str: *const c_char,
        bold: bool,
        italic: bool,
    );
    fn ui_draw_triangle(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, color: u32);
    fn ui_get_card_text_width(scale: f32, str: *const c_char) -> f32;
    fn ui_draw_card_text_mono(x: f32, y: f32, scale: f32, color: u32, str: *const c_char);
    fn ui_get_card_text_width_mono(scale: f32, str: *const c_char) -> f32;
    fn ui_anim_open(
        path: *const c_char,
        width: *mut c_int,
        height: *mut c_int,
        frames: *mut c_int,
    ) -> c_int;
    fn ui_anim_tick(id: c_int, elapsed_ms: u32);
    fn ui_anim_draw(id: c_int, x: f32, y: f32, w: f32, h: f32);
    fn ui_anim_set_playing(id: c_int, playing: bool);
    fn ui_anim_set_loop(id: c_int, loop_: bool);
    fn ui_anim_restart(id: c_int);
    fn ui_anim_is_playing(id: c_int) -> bool;
    fn ui_anim_finished(id: c_int) -> bool;
    fn ui_anim_close_all();
    fn ui_prepare_card_text_checked(scale: f32, str: *const c_char) -> bool;
    fn ui_commit_card_text();
    fn ui_reset_card_text();
    fn ui_media_image(path: *const c_char, width: *mut c_int, height: *mut c_int) -> c_int;
    fn ui_media_refresh();
    fn ui_media_draw(id: c_int, x: f32, y: f32, w: f32, h: f32);
    fn ui_media_prefetch(path: *const c_char) -> bool;
    fn ui_media_prefetch_clear();
    fn ui_audio_play(path: *const c_char) -> bool;
    fn ui_sfx_play_pcm(samples: *const i16, count: usize, rate: c_int, volume: f32) -> bool;
    fn ui_audio_decode(path: *const c_char) -> bool;
    fn ui_audio_prefetch(path: *const c_char) -> bool;
    fn ui_audio_prefetch_clear();
    fn ui_audio_stop();
    fn ui_audio_is_playing() -> bool;
    fn ui_audio_set_speed(speed: f32);
    fn ui_draw_status_compact(
        x_right: f32,
        y: f32,
        scale: f32,
        sync_state: c_int,
        items: *const u8,
        count: c_int,
    ) -> f32;
    fn ui_draw_sync_icon(x: f32, y: f32, size: f32, state: c_int);
    fn ui_draw_icon_undo(x: f32, y: f32, size: f32, color: u32);
    fn ui_draw_nasal_circle(cx: f32, cy: f32, radius: f32, thickness: f32, color: u32);
    fn ui_ruby_collision_shift(
        has_prev_ruby: bool,
        prev_ruby_right: f32,
        nominal_x: f32,
        base_advance: f32,
        ruby_width: f32,
    ) -> f32;
    fn ui_set_battery_linear(linear: bool);
    fn ui_draw_scroll_indicator(x_right: f32, y: f32, w: f32, h: f32, scroll: f32, max_scroll: f32);

    fn ui_draw_nav_tab(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: *const c_char,
        icon_type: c_int,
        active: bool,
    );
    fn ui_draw_deck_row(
        y: f32,
        w: f32,
        name: *const c_char,
        level: c_int,
        has_children: bool,
        expanded: bool,
        due_count: u32,
        new_count: u32,
        learn_count: u32,
        selected: bool,
    );
    fn ui_draw_scrollbar(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        total_items: c_int,
        visible_items: c_int,
        scroll_pos: c_int,
    );
    fn ui_draw_button(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: *const c_char,
        subtext: *const c_char,
        style: c_int,
        pressed: bool,
    );

}

// Citro2D renders Fluent's invisible direction isolates as missing glyphs.
// Current UI locales are left-to-right; leave translated text and values
// intact.
fn display_text(text: &str) -> Cow<'_, str> {
    if text
        .chars()
        .any(|c| matches!(c, '\u{2066}'..='\u{2069}' | '\n' | '\r'))
    {
        Cow::Owned(
            text.chars()
                .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}'))
                .map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c })
                .collect(),
        )
    } else {
        Cow::Borrowed(text)
    }
}

pub struct Ui;

impl Ui {
    pub fn wifi_connected() -> bool {
        unsafe { ui_wifi_connected() }
    }
    pub fn wifi_connected_now() -> bool {
        unsafe { ui_wifi_connected_now() }
    }
    pub fn keyboard(hint: &str, initial: &str) -> Result<Option<String>, String> {
        Self::keyboard_with_mode(hint, initial, false)
    }
    pub fn keyboard_secret(hint: &str) -> Result<Option<String>, String> {
        Self::keyboard_with_mode(hint, "", true)
    }
    fn keyboard_with_mode(
        hint: &str,
        initial: &str,
        secret: bool,
    ) -> Result<Option<String>, String> {
        let hint = CString::new(hint).map_err(|e| e.to_string())?;
        let initial = CString::new(initial).map_err(|e| e.to_string())?;
        let cancel = CString::new(tr("Cancel")).unwrap();
        let accept = CString::new(tr("Accept")).unwrap();
        let mut output = vec![0u8; 8192];
        match unsafe {
            ui_keyboard(
                hint.as_ptr(),
                initial.as_ptr(),
                output.as_mut_ptr().cast(),
                output.len(),
                secret,
                cancel.as_ptr(),
                accept.as_ptr(),
            )
        } {
            1 => {
                let end = output.iter().position(|b| *b == 0).unwrap_or(output.len());
                let value = String::from_utf8(output[..end].to_vec())
                    .map(Some)
                    .map_err(|e| e.to_string());
                if secret {
                    output.fill(0);
                }
                value
            }
            0 => Ok(None),
            _ => Err(tr("Could not open Nintendo 3DS keyboard.").into()),
        }
    }

    pub fn fit_text(center: f32, y: f32, scale: f32, width: f32, color: u32, text: &str) {
        let text = Self::ellipsize(text, scale, width);
        Self::draw_text_centered(center, y, scale, color, &text);
    }

    pub fn ellipsize(text: &str, scale: f32, width: f32) -> String {
        if Self::get_text_width(scale, text) <= width {
            return text.to_owned();
        }
        let ends: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let mut low = 0;
        let mut high = ends.len() - 1;
        while low < high {
            let mid = (low + high + 1) / 2;
            if Self::get_text_width(scale, &format!("{}...", &text[..ends[mid]])) <= width {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        format!("{}...", &text[..ends[low]])
    }

    pub fn init() -> bool {
        unsafe {
            ui_init(
                CARD_FONT.as_ptr().cast(),
                CARD_FONT.len(),
                FALLBACK_FONT.as_ptr().cast(),
                FALLBACK_FONT.len(),
                anki::is_new_3ds(),
            )
        }
    }

    pub fn lower_worker_priority() {
        unsafe { ui_lower_worker_priority() }
    }

    pub fn fini() {
        unsafe { ui_fini() }
    }

    pub fn apply_theme() {
        let theme = theme();
        unsafe { ui_set_theme(&theme) }
    }

    pub fn frame_begin() {
        unsafe { ui_frame_begin() }
    }

    pub fn frame_end() {
        unsafe { ui_frame_end() }
    }

    pub fn target_top(bg_color: u32) {
        unsafe { ui_target_top(bg_color) }
    }

    pub fn target_bottom(bg_color: u32) {
        unsafe { ui_target_bottom(bg_color) }
    }

    pub fn draw_rect(x: f32, y: f32, w: f32, h: f32, color: u32) {
        unsafe { ui_draw_rect(x, y, w, h, color) }
    }

    pub fn draw_rounded_rect(x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        unsafe { ui_draw_rounded_rect(x, y, w, h, radius, color) }
    }

    pub fn draw_line(x0: f32, y0: f32, x1: f32, y1: f32, thickness: f32, color: u32) {
        unsafe { ui_draw_line(x0, y0, x1, y1, thickness, color) }
    }

    pub fn draw_triangle(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, color: u32) {
        unsafe { ui_draw_triangle(x0, y0, x1, y1, x2, y2, color) }
    }

    pub fn draw_text(x: f32, y: f32, scale: f32, color: u32, s: &str) {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_draw_text(x, y, scale, color, c_str.as_ptr()) }
        }
    }

    pub fn draw_text_centered(x_center: f32, y: f32, scale: f32, color: u32, s: &str) {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_draw_text_centered(x_center, y, scale, color, c_str.as_ptr()) }
        }
    }

    pub fn draw_text_right(x_right: f32, y: f32, scale: f32, color: u32, s: &str) {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_draw_text_right(x_right, y, scale, color, c_str.as_ptr()) }
        }
    }

    pub fn get_text_width(scale: f32, s: &str) -> f32 {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_get_text_width(scale, c_str.as_ptr()) }
        } else {
            0.0
        }
    }

    pub fn draw_card_text(
        x: f32,
        y: f32,
        scale: f32,
        color: u32,
        s: &str,
        bold: bool,
        italic: bool,
    ) {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_draw_card_text(x, y, scale, color, c_str.as_ptr(), bold, italic) }
        }
    }

    pub fn get_card_text_width(scale: f32, s: &str) -> f32 {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_get_card_text_width(scale, c_str.as_ptr()) }
        } else {
            0.0
        }
    }

    pub fn draw_card_text_mono(x: f32, y: f32, scale: f32, color: u32, s: &str) {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_draw_card_text_mono(x, y, scale, color, c_str.as_ptr()) }
        }
    }

    pub fn get_card_text_width_mono(scale: f32, s: &str) -> f32 {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_get_card_text_width_mono(scale, c_str.as_ptr()) }
        } else {
            0.0
        }
    }

    pub fn anim_open(path: &str) -> AnimLoad {
        let Some(_guard) = try_lock_codec() else {
            return AnimLoad::Busy;
        };
        let Some(c_str) = CString::new(path.as_bytes()).ok() else {
            return AnimLoad::Unsupported;
        };
        let mut width = 0;
        let mut height = 0;
        let mut frames = 0;
        let id = unsafe { ui_anim_open(c_str.as_ptr(), &mut width, &mut height, &mut frames) };
        if id >= 0 {
            AnimLoad::Ready(id, width, height, frames)
        } else {
            AnimLoad::Unsupported
        }
    }

    pub fn anim_tick(id: i32, elapsed_ms: u32) {
        unsafe { ui_anim_tick(id as c_int, elapsed_ms) }
    }

    pub fn anim_draw(id: i32, x: f32, y: f32, w: f32, h: f32) {
        unsafe { ui_anim_draw(id as c_int, x, y, w, h) }
    }

    pub fn anim_set_playing(id: i32, playing: bool) {
        unsafe { ui_anim_set_playing(id as c_int, playing) }
    }

    pub fn anim_set_loop(id: i32, loop_: bool) {
        unsafe { ui_anim_set_loop(id as c_int, loop_) }
    }

    pub fn anim_restart(id: i32) {
        unsafe { ui_anim_restart(id as c_int) }
    }

    pub fn anim_is_playing(id: i32) -> bool {
        unsafe { ui_anim_is_playing(id as c_int) }
    }

    pub fn anim_finished(id: i32) -> bool {
        unsafe { ui_anim_finished(id as c_int) }
    }

    pub fn anim_close_all() {
        let _guard = lock_codec();
        unsafe { ui_anim_close_all() }
    }

    pub fn prepare_card_text(scale: f32, s: &str) -> bool {
        if let Ok(c_str) = CString::new(display_text(s).as_bytes()) {
            unsafe { ui_prepare_card_text_checked(scale, c_str.as_ptr()) }
        } else {
            false
        }
    }

    pub fn commit_card_text() {
        unsafe { ui_commit_card_text() }
    }

    pub fn reset_card_text() {
        unsafe { ui_reset_card_text() }
    }

    pub fn take_requested_image() -> Option<String> {
        REQUESTED_IMAGE.take()
    }

    pub fn media_image(path: &str) -> ImageLoad {
        let Some(_guard) = try_lock_codec() else {
            return ImageLoad::Busy;
        };
        if MEDIA_REFRESH.swap(false, std::sync::atomic::Ordering::Relaxed) {
            unsafe { ui_media_refresh() };
        }
        let primary = Self::media_image_locked(path);
        if matches!(primary, ImageLoad::Ready(..)) {
            return primary;
        }
        let fallback = fallback_media_path(path)
            .map_or(ImageLoad::Missing, |path| Self::media_image_locked(&path));
        if matches!(fallback, ImageLoad::Ready(..)) {
            return fallback;
        }
        if matches!(primary, ImageLoad::Busy) || matches!(fallback, ImageLoad::Busy) {
            REQUESTED_IMAGE.with_borrow_mut(|slot| {
                if slot.is_none() {
                    *slot = Some(path.to_owned());
                }
            });
            return ImageLoad::Busy;
        }
        ImageLoad::Missing
    }

    fn media_image_locked(path: &str) -> ImageLoad {
        let Ok(c_str) = CString::new(path.as_bytes()) else {
            return ImageLoad::Missing;
        };
        let mut width = 0;
        let mut height = 0;
        match unsafe { ui_media_image(c_str.as_ptr(), &mut width, &mut height) } {
            -2 => ImageLoad::Busy,
            id if id >= 0 => ImageLoad::Ready(id, width, height),
            _ => ImageLoad::Missing,
        }
    }

    pub fn media_draw(id: i32, x: f32, y: f32, w: f32, h: f32) {
        unsafe { ui_media_draw(id, x, y, w, h) }
    }

    pub fn media_prefetch(path: &str) -> bool {
        let _guard = lock_codec();
        if Self::media_prefetch_locked(path) {
            return true;
        }
        fallback_media_path(path).is_some_and(|root| Self::media_prefetch_locked(&root))
    }

    fn media_prefetch_locked(path: &str) -> bool {
        CString::new(path.as_bytes())
            .map(|c_str| unsafe { ui_media_prefetch(c_str.as_ptr()) })
            .unwrap_or(false)
    }

    pub fn media_prefetch_clear() {
        let _guard = lock_codec();
        unsafe { ui_media_prefetch_clear() }
    }

    pub fn media_refresh() {
        MEDIA_REFRESH.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn audio_play(path: &str) -> AudioAttempt {
        let Some(_guard) = try_lock_codec() else {
            return AudioAttempt::Busy;
        };
        if Self::audio_play_locked(path) {
            return AudioAttempt::Done(true);
        }
        AudioAttempt::Done(
            fallback_media_path(path).is_some_and(|root| Self::audio_play_locked(&root)),
        )
    }

    fn audio_play_locked(path: &str) -> bool {
        CString::new(path.as_bytes())
            .map(|c_str| unsafe { ui_audio_play(c_str.as_ptr()) })
            .unwrap_or(false)
    }

    pub fn audio_decode(path: &str) -> AudioAttempt {
        let Some(_guard) = try_lock_codec() else {
            return AudioAttempt::Busy;
        };
        if Self::audio_decode_locked(path) {
            return AudioAttempt::Done(true);
        }
        AudioAttempt::Done(
            fallback_media_path(path).is_some_and(|root| Self::audio_decode_locked(&root)),
        )
    }

    fn audio_decode_locked(path: &str) -> bool {
        CString::new(path.as_bytes())
            .map(|c_str| unsafe { ui_audio_decode(c_str.as_ptr()) })
            .unwrap_or(false)
    }

    pub fn audio_prefetch(path: &str) -> bool {
        let _guard = lock_codec();
        if Self::audio_prefetch_locked(path) {
            return true;
        }
        fallback_media_path(path).is_some_and(|root| Self::audio_prefetch_locked(&root))
    }

    fn audio_prefetch_locked(path: &str) -> bool {
        CString::new(path.as_bytes())
            .map(|c_str| unsafe { ui_audio_prefetch(c_str.as_ptr()) })
            .unwrap_or(false)
    }

    pub fn audio_prefetch_clear() {
        let _guard = lock_codec();
        unsafe { ui_audio_prefetch_clear() }
    }

    pub fn audio_stop() {
        unsafe { ui_audio_stop() }
    }

    pub fn audio_is_playing() -> bool {
        unsafe { ui_audio_is_playing() }
    }

    pub fn audio_set_speed(speed: f32) {
        unsafe { ui_audio_set_speed(speed) }
    }

    pub fn sfx_play_pcm(samples: &[i16], rate: i32, volume: f32) -> bool {
        if samples.is_empty() {
            return false;
        }
        unsafe { ui_sfx_play_pcm(samples.as_ptr(), samples.len(), rate, volume) }
    }

    pub fn draw_status_compact(
        x_right: f32,
        y: f32,
        scale: f32,
        sync_state: i32,
        items: &[u8],
    ) -> f32 {
        unsafe {
            ui_draw_status_compact(
                x_right,
                y,
                scale,
                sync_state as c_int,
                items.as_ptr(),
                items.len() as c_int,
            )
        }
    }

    pub fn draw_sync_icon(x: f32, y: f32, size: f32, state: i32) {
        unsafe { ui_draw_sync_icon(x, y, size, state as c_int) }
    }

    pub fn draw_icon_undo(x: f32, y: f32, size: f32, color: u32) {
        unsafe { ui_draw_icon_undo(x, y, size, color) }
    }

    pub fn draw_nasal_circle(cx: f32, cy: f32, radius: f32, thickness: f32, color: u32) {
        unsafe { ui_draw_nasal_circle(cx, cy, radius, thickness, color) }
    }

    pub fn ruby_collision_shift(
        has_prev_ruby: bool,
        prev_ruby_right: f32,
        nominal_x: f32,
        base_advance: f32,
        ruby_width: f32,
    ) -> f32 {
        unsafe {
            ui_ruby_collision_shift(
                has_prev_ruby,
                prev_ruby_right,
                nominal_x,
                base_advance,
                ruby_width,
            )
        }
    }

    pub fn set_battery_linear(linear: bool) {
        unsafe { ui_set_battery_linear(linear) }
    }

    pub fn draw_scroll_indicator(x: f32, y: f32, w: f32, h: f32, scroll: f32, max_scroll: f32) {
        unsafe { ui_draw_scroll_indicator(x, y, w, h, scroll, max_scroll) }
    }

    pub fn draw_nav_tab(x: f32, y: f32, w: f32, h: f32, label: &str, icon_type: i32, active: bool) {
        if let Ok(c_str) = CString::new(display_text(label).as_bytes()) {
            unsafe { ui_draw_nav_tab(x, y, w, h, c_str.as_ptr(), icon_type as c_int, active) }
        }
    }

    pub fn draw_deck_row(
        y: f32,
        w: f32,
        name: &str,
        level: i32,
        has_children: bool,
        expanded: bool,
        due_count: u32,
        new_count: u32,
        learn_count: u32,
        selected: bool,
    ) {
        if let Ok(c_str) = CString::new(display_text(name).as_bytes()) {
            unsafe {
                ui_draw_deck_row(
                    y,
                    w,
                    c_str.as_ptr(),
                    level as c_int,
                    has_children,
                    expanded,
                    due_count,
                    new_count,
                    learn_count,
                    selected,
                )
            }
        }
    }

    pub fn draw_scrollbar(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        total_items: usize,
        visible_items: usize,
        scroll_pos: usize,
    ) {
        unsafe {
            ui_draw_scrollbar(
                x,
                y,
                w,
                h,
                total_items as c_int,
                visible_items as c_int,
                scroll_pos as c_int,
            )
        }
    }

    pub fn draw_button(
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: &str,
        subtext: Option<&str>,
        style: i32,
        pressed: bool,
    ) {
        let (x, y, w, h, pressed, glow) =
            super::anim::adjust_button(x, y, w, h, style, pressed);
        if let Some(color) = glow {
            super::anim::draw_button_halo(x, y, w, h, color);
        }
        if let Ok(c_text) = CString::new(display_text(text).as_bytes()) {
            let c_sub = subtext.and_then(|s| CString::new(display_text(s).as_bytes()).ok());
            let sub_ptr = c_sub
                .as_ref()
                .map(|c| c.as_ptr())
                .unwrap_or(std::ptr::null());
            unsafe {
                ui_draw_button(
                    x,
                    y,
                    w,
                    h,
                    c_text.as_ptr(),
                    sub_ptr,
                    style as c_int,
                    pressed,
                )
            }
        }
    }
}

#[derive(Clone)]
struct CardPiece {
    text: String,
    style: Style,
    x: f32,
    width: f32,
    base_width: f32,
    ruby_width: f32,
    ruby: Option<String>,
    rise: f32,
    scale: f32,
    pitch_marker: Option<PitchMarker>,
    /// Hint toggle pill (`Inline::HintToggle` id).
    hint: Option<u16>,
    /// Type-answer input box (`Inline::TypeInput`).
    typebox: bool,
}

struct CardLine {
    top: f32,
    height: f32,
    ruby_height: f32,
    upper: f32,
    width: f32,
    avail_width: f32,
    pitch_height: f32,
    marker: Option<String>,
    pieces: Vec<CardPiece>,
    rule: bool,
    indent: f32,
    align: TextAlign,
    bounds: Option<(f32, f32)>,
}

struct LineDraft {
    pieces: Vec<CardPiece>,
    x: f32,
    ruby_height: f32,
    upper: f32,
    lower: f32,
    max_scale: f32,
    pitch_height: f32,
    marker: Option<String>,
    last_ruby_right: Option<f32>,
    last_ruby_piece: Option<usize>,
    had_space_since_ruby: bool,
}

impl LineDraft {
    fn new(x: f32, marker: Option<String>) -> Self {
        Self {
            pieces: Vec::new(),
            x,
            ruby_height: 0.0,
            upper: 0.0,
            lower: 0.0,
            max_scale: 1.0,
            pitch_height: 0.0,
            marker,
            last_ruby_right: None,
            last_ruby_piece: None,
            had_space_since_ruby: false,
        }
    }

    fn has_content(&self) -> bool {
        !self.pieces.is_empty()
    }
}

#[derive(Clone, Copy)]
struct CardMetrics {
    avail_width: f32,
    font_scale: f32,
    nominal: f32,
    marker_offset: f32,
    indent: f32,
    align: TextAlign,
    bounds: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AnimStatus {
    #[default]
    Loading,
    Downloading,
    Ready,
    UnsupportedVideo,
}

#[derive(Clone, Debug, Default)]
pub struct AnimHandle {
    pub path: String,
    pub id: i32,
    pub still_tex: Option<i32>,
    pub width: f32,
    pub height: f32,
    pub frames: i32,
    pub playing: bool,
    pub supported: bool,
    pub status: AnimStatus,
    pub video: bool,
    pub autoplay: bool,
}

impl AnimHandle {
    fn has_video_controls(&self) -> bool {
        (super::review_text::is_video_filename(&self.path) && self.supported)
            || (self.supported && self.still_tex.is_none() && self.frames > 1 && is_animated_image(&self.path))
    }
}

struct PendingImage {
    top: f32,
    x: f32,
    width: f32,
    height: f32,
    downloading: bool,
}

struct PlacedAnim {
    handle: usize,
    top: f32,
    x: f32,
    width: f32,
    height: f32,
}

struct PlacedCode {
    top: f32,
    height: f32,
    indent: f32,
    lines: Vec<String>,
}

struct TableGrid {
    top: f32,
    height: f32,
    col_x: Vec<f32>,
    row_y: Vec<f32>,
    header: Vec<(f32, f32, f32, f32)>,
}

struct CardImage {
    texture: i32,
    top: f32,
    x: f32,
    width: f32,
    height: f32,
}

struct PlacedBox {
    top: f32,
    height: f32,
    x: f32,
    width: f32,
    style: BoxStyle,
}

fn media_image_limit() -> usize {
    unsafe { ui_media_image_limit() as usize }
}

fn image_name(path: &str) -> &str {
    path.rsplit(|ch| ch == '/' || ch == '\\')
        .next()
        .unwrap_or(path)
}

thread_local! {
    static REQUESTED_IMAGE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
static MEDIA_REFRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static CODEC_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn lock_codec() -> std::sync::MutexGuard<'static, ()> {
    CODEC_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn try_lock_codec() -> Option<std::sync::MutexGuard<'static, ()>> {
    CODEC_LOCK.try_lock().ok()
}

pub enum ImageLoad {
    Ready(i32, i32, i32),
    Missing,
    Busy,
}

pub enum AnimLoad {
    Ready(i32, i32, i32, i32),
    Unsupported,
    Busy,
}

pub enum AudioAttempt {
    Done(bool),
    Busy,
}

fn fallback_media_path(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let root = format!("{}/{name}", super::backend::MEDIA_DIR);
    if path != root {
        return Some(root);
    }
    let sharded =
        anki::media::files::sharded_path(std::path::Path::new(super::backend::MEDIA_DIR), name)
            .to_string_lossy()
            .into_owned();
    (sharded != path).then_some(sharded)
}

#[derive(Default)]
pub struct RichTextLayout {
    html: Arc<str>,
    css: Arc<str>,
    parser: Option<std::thread::JoinHandle<Vec<Block>>>,
    blocks: Vec<Block>,
    dark_mode: bool,
    media_syncing: bool,
    image_paths: Vec<String>,
    width: f32,
    font_scale: f32,
    spacing: f32,
    typed: String,
    open_hints: HashSet<u16>,
    hint_order: Vec<u16>,
    lines: Vec<CardLine>,
    images: Vec<CardImage>,
    pending_images: Vec<PendingImage>,
    tables: Vec<TableGrid>,
    codes: Vec<PlacedCode>,
    quote_bars: Vec<(f32, f32, f32)>,
    boxes: Vec<PlacedBox>,
    anims: Vec<AnimHandle>,
    controls: Vec<AnimHandle>,
    placed_anims: Vec<PlacedAnim>,
    content_height: f32,
    ready: bool,
}

struct LayoutScratch<'a> {
    lines: Vec<CardLine>,
    tables: Vec<TableGrid>,
    codes: Vec<PlacedCode>,
    bars: Vec<(f32, f32, f32)>,
    boxes: Vec<PlacedBox>,
    placed: Vec<PlacedAnim>,
    images: Vec<CardImage>,
    pending_images: Vec<PendingImage>,
    used_images: HashSet<String>,
    saw_img_tag: bool,
    busy: bool,
    media_syncing: bool,
    image_paths: &'a [String],
    font_scale: f32,
    nominal: f32,
    block_gap: f32,
    section_gap: f32,
    list_gap: f32,
    rule_height: f32,
}

impl RichTextLayout {
    pub fn parsing(&self) -> bool {
        self.parser.is_some()
    }

    pub fn invalidate(&mut self) {
        self.ready = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_text(
        &mut self,
        html: &str,
        css: &str,
        dark_mode: bool,
        images: &[String],
        width: f32,
        font_scale: f32,
        hints_open: &HashSet<u16>,
        typed: &str,
        media_syncing: bool,
    ) {
        let font_scale = font_scale.clamp(0.5, 2.5);
        let spacing = super::i18n::spacing_factor();
        let changed =
            self.html.as_ref() != html || self.css.as_ref() != css || self.dark_mode != dark_mode;
        if self
            .parser
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
        {
            return;
        }
        if let Some(thread) = self.parser.take() {
            self.blocks = thread.join().unwrap_or_default();
        }
        if self.ready && !changed && self.media_syncing == media_syncing
            && self.image_paths == images
            && (self.width - width).abs() < 0.01
            && (self.font_scale - font_scale).abs() < 0.001
            && (self.spacing - spacing).abs() < 0.001
            && &self.open_hints == hints_open
            && self.typed == typed
        {
            return;
        }
        if changed {
            self.html = html.into();
            self.css = css.into();
            self.dark_mode = dark_mode;
            self.ready = false;
            self.blocks.clear();
            if html.len().saturating_add(css.len()) > 8192 {
                let html = Arc::clone(&self.html);
                let css = Arc::clone(&self.css);
                self.parser = std::thread::Builder::new()
                    .name("card-html".into())
                    .stack_size(512 * 1024)
                    .spawn(move || {
                        Ui::lower_worker_priority();
                        super::review_text::parse_html_with_css(&html, &css, dark_mode)
                    })
                    .ok();
                if self.parser.is_some() {
                    self.controls.clear();
                    self.hint_order.clear();
                    return;
                }
            }
            self.blocks = super::review_text::parse_html_with_css(html, css, dark_mode);
        }
        self.media_syncing = media_syncing;
        self.image_paths.clear();
        self.image_paths.extend(images.iter().cloned());
        self.images.clear();
        self.pending_images.clear();
        self.boxes.clear();
        self.width = width;
        self.font_scale = font_scale;
        self.spacing = spacing;
        self.typed.clear();
        self.typed.push_str(typed);
        self.open_hints = hints_open.clone();

        let blocks = std::mem::take(&mut self.blocks);
        self.hint_order = collect_hint_ids(&blocks);
        let anim_busy = self.open_anims(&blocks, media_syncing);
        let nominal = CARD_LINE_HEIGHT * font_scale * spacing;
        let block_gap = CARD_BLOCK_GAP * font_scale * spacing;
        let section_gap = CARD_SECTION_GAP * font_scale * spacing;
        let list_gap = CARD_LIST_GAP * font_scale * spacing;
        let rule_height = CARD_RULE_HEIGHT * font_scale * spacing;
        let mut scratch = LayoutScratch {
            lines: Vec::new(),
            tables: Vec::new(),
            codes: Vec::new(),
            bars: Vec::new(),
            boxes: Vec::new(),
            placed: Vec::new(),
            images: Vec::new(),
            pending_images: Vec::new(),
            used_images: HashSet::new(),
            saw_img_tag: false,
            busy: anim_busy,
            media_syncing,
            image_paths: images,
            font_scale,
            nominal,
            block_gap,
            section_gap,
            list_gap,
            rule_height,
        };
        let mut cursor = 0.0f32;
        let mut first = true;
        let mut headword_pending = true;
        self.layout_blocks(
            &blocks,
            0.0,
            0,
            width,
            TextAlign::Center,
            &mut scratch,
            &mut cursor,
            &mut first,
            &mut headword_pending,
        );
        if !scratch.saw_img_tag {
            for path in images {
                if scratch.used_images.contains(path) || scratch.images.len() >= media_image_limit() {
                    continue;
                }
                if !first {
                    cursor += block_gap;
                }
                place_resolved_image(
                    path,
                    0.0,
                    width,
                    None,
                    None,
                    &mut scratch.images,
                    &mut scratch.pending_images,
                    &mut cursor,
                    &mut scratch.busy,
                    scratch.media_syncing,
                );
                first = false;
            }
        }
        self.blocks = blocks;
        self.content_height = cursor;
        self.lines = scratch.lines;
        self.images = scratch.images;
        self.pending_images = scratch.pending_images;
        self.tables = scratch.tables;
        self.codes = scratch.codes;
        self.quote_bars = scratch.bars;
        self.boxes = scratch.boxes;
        self.placed_anims = scratch.placed;
        self.ready = !scratch.busy;
    }

    /// Hint ids in document order for the bottom-screen toggle buttons.
    pub fn hint_ids(&self) -> Vec<u16> {
        self.hint_order.clone()
    }

    /// Media that should expose video controls on the bottom screen.
    pub fn media_items(&self) -> &[AnimHandle] {
        &self.controls
    }

    pub fn tick_anims(&self, elapsed_ms: u32) {
        if self.parser.is_some() {
            return;
        }
        for anim in &self.anims {
            if anim.supported && anim.still_tex.is_none() && anim.id >= 0 && anim.playing {
                Ui::anim_tick(anim.id, elapsed_ms);
            }
        }
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height + 2.0 * CARD_Y_PADDING - TOP_HEIGHT).max(0.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_blocks(
        &self,
        blocks: &[Block],
        indent: f32,
        depth: u8,
        width: f32,
        default_align: TextAlign,
        scratch: &mut LayoutScratch<'_>,
        cursor: &mut f32,
        first: &mut bool,
        headword_pending: &mut bool,
    ) {
        let multi_block = blocks.len() > 1;
        for block in blocks {
            let between = if *first {
                0.0
            } else if matches!(block, Block::ListItem { .. }) {
                scratch.list_gap
            } else if matches!(block, Block::Section(_)) {
                scratch.section_gap
            } else {
                scratch.block_gap
            };
            match block {
                Block::Rule => {
                    *cursor += between;
                    scratch.lines.push(CardLine {
                        top: *cursor,
                        height: scratch.rule_height,
                        ruby_height: 0.0,
                        upper: 0.0,
                        width,
                        avail_width: width,
                        pitch_height: 0.0,
                        marker: None,
                        pieces: Vec::new(),
                        rule: true,
                        indent: 0.0,
                        align: TextAlign::Left,
                        bounds: None,
                    });
                    *cursor += scratch.rule_height;
                }
                Block::Paragraph(content) | Block::Section(content) => {
                    *cursor += between;
                    let block_scale =
                        if *headword_pending && multi_block && is_metadata_block(content) {
                            0.85
                        } else if *headword_pending {
                            let hw = headword_multiplier(content);
                            if !block_text(content).trim().is_empty() {
                                *headword_pending = false;
                            }
                            hw
                        } else {
                            1.0
                        };
                    let align = resolve_block_align(content, default_align);
                    self.layout_inlines(
                        content,
                        None,
                        width,
                        scratch.font_scale,
                        block_scale,
                        indent,
                        align,
                        None,
                        scratch,
                        cursor,
                        scratch.nominal,
                    );
                }
                Block::ListItem { marker, content } => {
                    *headword_pending = false;
                    *cursor += between;
                    let align = resolve_block_align(content, TextAlign::Left);
                    self.layout_inlines(
                        content,
                        Some(marker.clone()),
                        width,
                        scratch.font_scale,
                        1.0,
                        indent,
                        align,
                        None,
                        scratch,
                        cursor,
                        scratch.nominal,
                    );
                }
                Block::Table { rows } => {
                    *headword_pending = false;
                    *cursor += between;
                    self.layout_table(rows, indent, width, scratch, cursor);
                }
                Block::Code { text } => {
                    *headword_pending = false;
                    *cursor += between;
                    layout_code(
                        text,
                        indent,
                        scratch.font_scale,
                        scratch.nominal,
                        &mut scratch.codes,
                        cursor,
                    );
                }
                Block::Hint { id, content } => {
                    *cursor += between;
                    if self.open_hints.contains(id) {
                        let mut nested_first = true;
                        let mut nested_hw = false;
                        self.layout_blocks(
                            content,
                            indent,
                            depth,
                            width,
                            default_align,
                            scratch,
                            cursor,
                            &mut nested_first,
                            &mut nested_hw,
                        );
                    }
                }
                Block::Quote(inner) => {
                    *headword_pending = false;
                    *cursor += between;
                    let top = *cursor;
                    let mut nested_first = true;
                    let mut nested_hw = false;
                    self.layout_blocks(
                        inner,
                        indent + 10.0,
                        depth + 1,
                        width,
                        TextAlign::Left,
                        scratch,
                        cursor,
                        &mut nested_first,
                        &mut nested_hw,
                    );
                    if *cursor > top {
                        scratch.bars.push((top, *cursor - top, indent + 3.0));
                    }
                }
                Block::Callout { style, content } => {
                    let is_centered_box = style.align == TextAlign::Center
                        && style.border_left.is_none();
                    if !is_centered_box {
                        *headword_pending = false;
                    }
                    *cursor += between;
                    let box_x = indent;
                    let box_w = (width - box_x).max(24.0);
                    let inner_pad = if style.border_left.is_some() {
                        9.0
                    } else {
                        6.0
                    };
                    let pad_y = if style.bg.is_some() || style.border_all.is_some() {
                        5.0
                    } else {
                        2.0
                    };
                    let box_align = if style.align != TextAlign::Auto {
                        style.align
                    } else {
                        TextAlign::Left
                    };
                    let top = *cursor;
                    *cursor += pad_y;
                    let mut nested_first = true;
                    let mut nested_hw = is_centered_box && *headword_pending;
                    self.layout_blocks(
                        content,
                        indent + inner_pad,
                        depth + 1,
                        (width - inner_pad.min(6.0)).max(indent + inner_pad + 24.0),
                        box_align,
                        scratch,
                        cursor,
                        &mut nested_first,
                        &mut nested_hw,
                    );
                    if is_centered_box && !nested_hw {
                        *headword_pending = false;
                    }
                    *cursor += pad_y;
                    if *cursor > top + 2.0 * pad_y {
                        scratch.boxes.push(PlacedBox {
                            top,
                            height: *cursor - top,
                            x: box_x,
                            width: box_w,
                            style: *style,
                        });
                    }
                }
            }
            *first = false;
        }
    }

    fn open_anims(&mut self, blocks: &[Block], media_syncing: bool) -> bool {
        let known: Vec<i32> = self
            .anims
            .iter()
            .filter_map(|anim| (anim.id >= 0).then_some(anim.id))
            .collect();
        self.anims.clear();
        self.controls.clear();
        let mut medias = Vec::new();
        collect_media(blocks, &mut medias);
        let mut videos = 0usize;
        let mut animated = 0usize;
        let mut any_busy = false;
        for (path, autoplay, loop_) in medias {
            let animated_image = is_animated_image(&path);
            let actual_video = super::review_text::is_video_filename(&path);
            let can_open = if animated_image {
                let can = animated < 2;
                animated += 1;
                can
            } else {
                let can = videos < 1;
                videos += 1;
                can
            };
            let disk_path = resolve_anim_disk_path(&path);
            let Some(resolved) = disk_path else {
                let status = if actual_video && !path.to_ascii_lowercase().ends_with(".avi") {
                    AnimStatus::UnsupportedVideo
                } else if media_syncing {
                    AnimStatus::Downloading
                } else if actual_video {
                    AnimStatus::UnsupportedVideo
                } else {
                    AnimStatus::Loading
                };
                self.anims.push(AnimHandle {
                    path,
                    id: -1,
                    still_tex: None,
                    width: 0.0,
                    height: 0.0,
                    frames: 0,
                    playing: false,
                    supported: false,
                    status,
                    video: actual_video,
                    autoplay,
                });
                continue;
            };
            let mut id = -1;
            let mut still_tex = None;
            let mut width = 0;
            let mut height = 0;
            let mut frames = 0;
            let mut status = if actual_video {
                AnimStatus::UnsupportedVideo
            } else {
                AnimStatus::Loading
            };
            let mut busy_open = false;
            if can_open {
                match Ui::anim_open(&resolved) {
                    AnimLoad::Ready(opened_id, w, h, f) if w > 0 && h > 0 => {
                        id = opened_id;
                        width = w;
                        height = h;
                        frames = f;
                        status = AnimStatus::Ready;
                    }
                    AnimLoad::Busy => {
                        any_busy = true;
                        busy_open = true;
                        status = AnimStatus::Loading;
                    }
                    _ => {}
                }
            }
            if status != AnimStatus::Ready && !busy_open && animated_image {
                match Ui::media_image(&resolved) {
                    ImageLoad::Ready(tex, w, h) if w > 0 && h > 0 => {
                        still_tex = Some(tex);
                        width = w;
                        height = h;
                        frames = 1;
                        status = AnimStatus::Ready;
                    }
                    ImageLoad::Busy => {
                        any_busy = true;
                        status = AnimStatus::Loading;
                    }
                    ImageLoad::Missing => {
                        status = if media_syncing {
                            AnimStatus::Downloading
                        } else {
                            AnimStatus::Loading
                        };
                    }
                    _ => {}
                }
            }
            let supported = status == AnimStatus::Ready;
            let fresh = supported && id >= 0 && !known.contains(&id);
            let playing = if !supported || still_tex.is_some() {
                false
            } else if fresh {
                if animated_image {
                    true
                } else {
                    autoplay || super::i18n::autoplay_video()
                }
            } else {
                Ui::anim_is_playing(id)
            };
            if fresh {
                Ui::anim_set_playing(id, playing);
                Ui::anim_set_loop(id, loop_);
            }
            self.anims.push(AnimHandle {
                path,
                id,
                still_tex,
                width: width as f32,
                height: height as f32,
                frames,
                playing,
                supported,
                status,
                video: actual_video,
                autoplay,
            });
        }
        self.controls = self
            .anims
            .iter()
            .filter(|anim| anim.has_video_controls())
            .cloned()
            .collect();
        any_busy
    }

    fn layout_table(
        &self,
        rows: &[Vec<Cell>],
        indent: f32,
        width: f32,
        scratch: &mut LayoutScratch<'_>,
        cursor: &mut f32,
    ) {
        let font_scale = scratch.font_scale;
        let nominal = scratch.nominal;
        let columns = rows
            .iter()
            .map(|row| row.iter().map(|cell| cell.colspan as usize).sum())
            .max()
            .unwrap_or(0);
        if columns == 0 {
            return;
        }
        // First pass: each column's minimum width (longest word) and
        // preferred width (unwrapped text), colspan shares split evenly.
        let scale = CARD_TEXT_SCALE * font_scale;
        let mut min_widths = vec![0.0f32; columns];
        let mut pref_widths = vec![0.0f32; columns];
        for row in rows {
            let mut column = 0usize;
            for cell in row {
                let span = cell.colspan.max(1) as usize;
                let text = cell_text(&cell.content);
                let mut longest = 0.0f32;
                for word in text.split_whitespace() {
                    longest = longest.max(Ui::get_card_text_width(scale, word));
                }
                let preferred = Ui::get_card_text_width(scale, &text);
                let pad = 8.0 * font_scale;
                for offset in 0..span {
                    if column + offset < columns {
                        min_widths[column + offset] =
                            min_widths[column + offset].max(longest / span as f32 + pad);
                        pref_widths[column + offset] =
                            pref_widths[column + offset].max(preferred / span as f32 + pad);
                    }
                }
                column += span;
            }
        }
        let avail = (width - indent).max(40.0);
        let total_min: f32 = min_widths.iter().sum();
        let total_pref: f32 = pref_widths.iter().sum();
        // Spread the width across columns in proportion; shrink the font to
        // 0.7x when even the minimum widths do not fit.
        let mut cell_scale = 1.0f32;
        let mut col_widths = vec![0.0f32; columns];
        if total_pref <= avail {
            let extra = avail - total_pref;
            for (index, width) in col_widths.iter_mut().enumerate() {
                let share = if total_pref > 0.0 {
                    pref_widths[index] / total_pref
                } else {
                    1.0 / columns as f32
                };
                *width = pref_widths[index] + extra * share;
            }
        } else if total_min <= avail {
            let extra = avail - total_min;
            let room: f32 = pref_widths
                .iter()
                .zip(min_widths.iter())
                .map(|(pref, min)| (pref - min).max(0.0))
                .sum();
            for (index, width) in col_widths.iter_mut().enumerate() {
                let share = if room > 0.0 {
                    (pref_widths[index] - min_widths[index]).max(0.0) / room
                } else {
                    1.0 / columns as f32
                };
                *width = min_widths[index] + extra * share;
            }
        } else {
            cell_scale = 0.7;
            for (index, width) in col_widths.iter_mut().enumerate() {
                *width = min_widths[index] * avail / total_min.max(1.0);
            }
        }
        let mut col_x = vec![0.0f32; columns + 1];
        for index in 0..columns {
            col_x[index + 1] = col_x[index] + col_widths[index];
        }
        let table_top = *cursor;
        let mut row_y = vec![table_top];
        let mut header = Vec::new();
        let cell_pad_x = 3.0 * font_scale;
        let cell_pad_y = 2.0 * font_scale;
        let min_row_h = nominal * cell_scale * 0.8 + cell_pad_y * 2.0;
        for row in rows {
            let row_top = *cursor;
            let mut height = min_row_h;
            let mut column = 0usize;
            let mut pending_headers = Vec::new();
            for cell in row {
                if column >= columns {
                    break;
                }
                let span = cell.colspan.max(1) as usize;
                let last = (column + span).min(columns);
                let cell_left = indent + col_x[column];
                let cell_right = indent + col_x[last];
                let cell_w = (cell_right - cell_left).max(8.0);
                let text_left = (cell_left + cell_pad_x).min(cell_right);
                let text_right = (cell_right - cell_pad_x).max(text_left + 4.0);
                let cell_align = resolve_block_align(
                    &cell.content,
                    if cell.header {
                        TextAlign::Center
                    } else {
                        TextAlign::Left
                    },
                );
                *cursor = row_top + cell_pad_y;
                self.layout_inlines(
                    &cell.content,
                    None,
                    text_right,
                    font_scale * cell_scale,
                    1.0,
                    text_left,
                    cell_align,
                    Some((cell_left, cell_right)),
                    scratch,
                    cursor,
                    nominal * cell_scale,
                );
                height = height.max((*cursor - row_top) + cell_pad_y);
                if cell.header {
                    pending_headers.push((cell_left, cell_w));
                }
                column += span;
            }
            *cursor = row_top + height;
            row_y.push(*cursor);
            for (x, w) in pending_headers {
                header.push((x, row_top, w, height.max(1.0)));
            }
        }
        // Header backgrounds use the row height, now known.
        scratch.tables.push(TableGrid {
            top: table_top,
            height: (*cursor - table_top).max(0.0),
            col_x: col_x.iter().map(|x| indent + x).collect(),
            row_y,
            header,
        });
    }

    pub fn draw_offset(&self, scroll: f32, offset_x: f32, offset_y: f32) {
        if self.parser.is_some() {
            return;
        }
        if self.lines.is_empty()
            && self.images.is_empty()
            && self.pending_images.is_empty()
            && self.tables.is_empty()
            && self.codes.is_empty()
            && self.boxes.is_empty()
            && self.placed_anims.is_empty()
        {
            return;
        }
        let total = self.content_height + 2.0 * CARD_Y_PADDING;
        let origin = if total <= TOP_HEIGHT {
            CARD_Y_PADDING + (TOP_HEIGHT - total) / 2.0
        } else {
            CARD_Y_PADDING - scroll.max(0.0)
        } + offset_y;
        let scale = CARD_TEXT_SCALE * self.font_scale;
        let ruby_scale = scale * CARD_RUBY_SCALE;
        if !self.prepare_visible(origin, scale, ruby_scale) {
            Ui::reset_card_text();
            let _ = self.prepare_visible(origin, scale, ruby_scale);
        }
        Ui::commit_card_text();
        let content_left = (TOP_WIDTH - self.width).max(0.0) / 2.0 + offset_x;
        for bx in &self.boxes {
            let top = origin + bx.top;
            if top > TOP_HEIGHT || top + bx.height < 0.0 {
                continue;
            }
            let x = content_left + bx.x;
            if let Some(bg) = bx.style.bg {
                let alpha = bx.style.bg_alpha.max(22);
                Ui::draw_rounded_rect(
                    x,
                    top,
                    bx.width,
                    bx.height,
                    4.0,
                    blend_over(theme().bg_top, bg, alpha),
                );
            }
            if let Some(border) = bx.style.border_all {
                let bc = rgba(border[0], border[1], border[2], 200);
                Ui::draw_line(x, top, x + bx.width, top, 1.0, bc);
                Ui::draw_line(x, top + bx.height, x + bx.width, top + bx.height, 1.0, bc);
                Ui::draw_line(x + bx.width, top, x + bx.width, top + bx.height, 1.0, bc);
                Ui::draw_line(x, top, x, top + bx.height, 1.0, bc);
            }
            if let Some(left) = bx.style.border_left {
                Ui::draw_rect(x, top, 2.5, bx.height, rgba(left[0], left[1], left[2], 255));
            }
        }
        for grid in &self.tables {
            for (x, y, w, h) in &grid.header {
                Ui::draw_rect(content_left + x, origin + y, *w, *h, theme().surface);
            }
        }
        for line in &self.lines {
            let top = origin + line.top;
            if top > TOP_HEIGHT || top + line.height < 0.0 {
                continue;
            }
            if line.rule {
                let y = top + line.height * 0.5;
                Ui::draw_line(
                    content_left,
                    y,
                    content_left + self.width,
                    y,
                    1.0,
                    theme().border,
                );
                continue;
            }
            let line_left = match line.align {
                TextAlign::Left => content_left + line.indent,
                TextAlign::Right => {
                    content_left + line.indent + (line.avail_width - line.width).max(0.0)
                }
                TextAlign::Center | TextAlign::Auto => {
                    content_left + line.indent + (line.avail_width - line.width).max(0.0) / 2.0
                }
            };
            let pitch_top = top + line.pitch_height + line.upper;
            let text_top = pitch_top + line.ruby_height;
            if let Some(marker) = &line.marker {
                if !marker.is_empty() {
                    Ui::draw_card_text(
                        line_left,
                        text_top,
                        scale,
                        theme().text_muted,
                        marker,
                        false,
                        false,
                    );
                }
            }
            let mut previous_piece: Option<&CardPiece> = None;
            let mut previous_base_right = 0.0;
            let mut previous_piece_end = 0.0;
            let mut previous_ruby_right: Option<f32> = None;
            for piece in &line.pieces {
                let x = line_left + piece.x;
                if let Some(marker) = &piece.pitch_marker {
                    self.draw_pitch_marker(marker, x, text_top, pitch_top, piece.width, scale);
                    previous_piece = None;
                    continue;
                }
                let text_scale = scale
                    * piece.scale
                    * if piece.style.sub || piece.style.sup {
                        0.7
                    } else {
                        1.0
                    };
                let y = text_top + piece.rise;
                let base_x = x + (piece.width - piece.base_width) / 2.0;
                let bar_y = pitch_top - CARD_PITCH_GAP * self.font_scale * piece.scale.max(1.0);
                let (color, diff_bg) = match piece.style.diff {
                    Some(DiffClass::Good) => (rgba(255, 255, 255, 255), Some(theme().diff_good)),
                    Some(DiffClass::Bad) => (rgba(255, 255, 255, 255), Some(theme().diff_bad)),
                    Some(DiffClass::Missed) => (theme().text_muted, None),
                    None => {
                        let color = if let Some(pill) = piece.style.pill {
                            pill_text_color(piece.style.color, pill, theme().text)
                        } else if let Some(rgb) = piece.style.color {
                            contrast_text_color(
                                rgb,
                                theme().bg_top,
                                theme().text,
                                piece.style.muted,
                            )
                        } else if piece.style.cloze_inactive || piece.style.muted {
                            theme().text_muted
                        } else if piece.style.cloze {
                            theme().new
                        } else if piece.style.bold {
                            theme().accent
                        } else {
                            theme().text
                        };
                        (color, None)
                    }
                };
                if let Some(pill) = piece.style.pill {
                    let pill_h = (17.0 * self.font_scale * piece.scale).max(14.5 * self.font_scale);
                    let pill_y = y - 1.5 * self.font_scale;
                    if let Some(border) = pill.border {
                        Ui::draw_rounded_rect(
                            x,
                            pill_y,
                            piece.width,
                            pill_h,
                            4.0,
                            blend_over(theme().bg_top, border, 220),
                        );
                        if pill.bg_alpha >= 16 {
                            Ui::draw_rounded_rect(
                                x + 1.0,
                                pill_y + 1.0,
                                (piece.width - 2.0).max(2.0),
                                (pill_h - 2.0).max(2.0),
                                3.0,
                                blend_over(theme().bg_top, pill.bg, pill.bg_alpha.max(45)),
                            );
                        } else {
                            Ui::draw_rounded_rect(
                                x + 1.0,
                                pill_y + 1.0,
                                (piece.width - 2.0).max(2.0),
                                (pill_h - 2.0).max(2.0),
                                3.0,
                                theme().surface,
                            );
                        }
                    } else if pill.bg_alpha >= 16 {
                        Ui::draw_rounded_rect(
                            x,
                            pill_y,
                            piece.width,
                            pill_h,
                            4.0,
                            blend_over(theme().bg_top, pill.bg, pill.bg_alpha.max(45)),
                        );
                    }
                }
                let highlight = diff_bg.or_else(|| {
                    piece
                        .style
                        .highlight
                        .map(|rgb| rgba(rgb[0], rgb[1], rgb[2], 255))
                        .or_else(|| {
                            (!piece.style.cloze_inactive && piece.style.cloze)
                                .then_some(theme().cloze_bg)
                        })
                });
                if let Some(highlight) = highlight {
                    let height = 15.0
                        * self.font_scale
                        * piece.scale
                        * if piece.style.sub || piece.style.sup {
                            0.7
                        } else {
                            1.0
                        };
                    Ui::draw_rect(base_x, y - 1.0, piece.base_width, height, highlight);
                }
                if piece.hint.is_some() {
                    let height = 17.0 * self.font_scale * piece.scale.max(1.0);
                    Ui::draw_rounded_rect(
                        x - 5.0,
                        y - 2.0,
                        piece.width + 10.0,
                        height,
                        height * 0.5,
                        theme().surface_alt,
                    );
                }
                if piece.typebox {
                    let height = 17.0 * self.font_scale;
                    Ui::draw_rounded_rect(x, y - 2.0, piece.width, height, 4.0, theme().surface);
                    Ui::draw_line(
                        x,
                        y + height - 2.0,
                        x + piece.width,
                        y + height - 2.0,
                        1.0,
                        theme().border,
                    );
                }
                if piece.style.mono {
                    Ui::draw_card_text_mono(base_x, y, text_scale, color, &piece.text);
                } else {
                    Ui::draw_card_text(
                        base_x,
                        y,
                        text_scale,
                        color,
                        &piece.text,
                        piece.style.bold || piece.style.cloze_active,
                        piece.style.italic,
                    );
                }
                if piece.style.underline || piece.style.diff == Some(DiffClass::Missed) {
                    let underline_y = y + 15.0
                        * self.font_scale
                        * piece.scale
                        * if piece.style.sub || piece.style.sup {
                            0.7
                        } else {
                            1.0
                        };
                    Ui::draw_line(
                        base_x,
                        underline_y,
                        base_x + piece.base_width,
                        underline_y,
                        1.0,
                        color,
                    );
                }
                if piece.style.pitch.high || piece.style.pitch.downstep || piece.style.pitch.upstep
                {
                    let pitch_color = piece
                        .style
                        .pitch
                        .color
                        .or(piece.style.color)
                        .map(|rgb| contrast_text_color(rgb, theme().bg_top, theme().pitch, false))
                        .unwrap_or(theme().pitch);
                    if piece.style.pitch.high {
                        let bar_start = match previous_piece {
                            Some(previous)
                                if previous.style.pitch.high
                                    && !previous.style.pitch.downstep
                                    && previous_piece_end < base_x =>
                            {
                                previous_base_right
                            }
                            _ => base_x,
                        };
                        Ui::draw_line(
                            bar_start,
                            bar_y,
                            base_x + piece.base_width,
                            bar_y,
                            1.5,
                            pitch_color,
                        );
                    }
                    if piece.style.pitch.downstep {
                        Ui::draw_line(
                            base_x + piece.base_width,
                            bar_y,
                            base_x + piece.base_width,
                            y + 4.5 * self.font_scale * piece.scale,
                            1.5,
                            pitch_color,
                        );
                    }
                    if piece.style.pitch.upstep {
                        Ui::draw_line(
                            base_x,
                            y + 2.0 * self.font_scale,
                            base_x,
                            bar_y,
                            1.5,
                            pitch_color,
                        );
                    }
                }
                if piece.style.pitch.nasal {
                    let nasal_color = piece
                        .style
                        .pitch
                        .nasal_color
                        .map(|rgb| rgba(rgb[0], rgb[1], rgb[2], 255))
                        .or_else(|| {
                            piece
                                .style
                                .color
                                .map(|rgb| rgba(rgb[0], rgb[1], rgb[2], 255))
                        })
                        .unwrap_or(theme().again_fg);
                    let radius = (2.1 * self.font_scale * piece.scale).clamp(1.7, 4.5);
                    let stroke = (1.1 * self.font_scale).clamp(1.0, 1.8);
                    let pad = nasal_pad(&piece.text, self.font_scale, piece.scale);
                    let glyph_right = base_x + piece.base_width - pad;
                    let cx = glyph_right + pad * 0.5;
                    let mut cy = y + 2.6 * self.font_scale * piece.scale;
                    if piece.style.pitch.high
                        || piece.style.pitch.downstep
                        || piece.style.pitch.upstep
                    {
                        cy = cy.max(bar_y + radius + 1.0);
                    }
                    Ui::draw_nasal_circle(cx, cy, radius, stroke, nasal_color);
                }
                if let Some(reading) = &piece.ruby {
                    let reading_scale = ruby_scale * piece.scale;
                    let mut ruby_x = x + (piece.width - piece.ruby_width) * 0.5;
                    let (min_x, max_x) = if let Some((b_left, b_right)) = line.bounds {
                        let left = content_left + b_left + 1.0;
                        let right = (content_left + b_right - piece.ruby_width - 1.0).max(left);
                        (left, right)
                    } else {
                        (1.0, (TOP_WIDTH - piece.ruby_width - 1.0).max(1.0))
                    };
                    ruby_x = ruby_x.clamp(min_x, max_x);
                    if let Some(previous_right) = previous_ruby_right {
                        ruby_x = ruby_x.max(previous_right + CARD_RUBY_MIN_GAP).min(max_x);
                    }
                    Ui::draw_card_text(
                        ruby_x,
                        top + line.pitch_height + line.upper,
                        reading_scale,
                        color,
                        reading,
                        false,
                        false,
                    );
                    previous_ruby_right = Some(ruby_x + piece.ruby_width);
                }
                previous_piece = Some(piece);
                previous_base_right = base_x + piece.base_width;
                previous_piece_end = x + piece.width;
            }
        }
        for image in &self.images {
            let top = origin + image.top;
            if top > TOP_HEIGHT || top + image.height < 0.0 {
                continue;
            }
            Ui::media_draw(
                image.texture,
                content_left + image.x,
                top,
                image.width,
                image.height,
            );
        }
        for code in &self.codes {
            let top = origin + code.top;
            if top > TOP_HEIGHT || top + code.height < 0.0 {
                continue;
            }
            let x = content_left + code.indent;
            let width = (self.width - code.indent).max(16.0);
            Ui::draw_rounded_rect(x, top, width, code.height, 6.0, theme().surface_alt);
            let mono_scale = scale;
            let advance = Ui::get_card_text_width_mono(mono_scale, "M").max(1.0);
            let line_height = CARD_LINE_HEIGHT * self.font_scale;
            let max_text = (width - 12.0).max(advance);
            for (index, line) in code.lines.iter().enumerate() {
                let y = top + 4.0 * self.font_scale + index as f32 * line_height;
                let mut display = line.clone();
                while Ui::get_card_text_width_mono(mono_scale, &display) > max_text
                    && !display.is_empty()
                {
                    display.pop();
                }
                if display.len() < line.len() {
                    while Ui::get_card_text_width_mono(mono_scale, &format!("{display}…"))
                        > max_text
                        && !display.is_empty()
                    {
                        display.pop();
                    }
                    display.push('…');
                }
                Ui::draw_card_text_mono(x + 6.0, y, mono_scale, theme().text, &display);
            }
        }
        for grid in &self.tables {
            let top = origin + grid.top;
            for x in &grid.col_x {
                Ui::draw_line(
                    content_left + x,
                    top,
                    content_left + x,
                    top + grid.height,
                    1.0,
                    theme().border,
                );
            }
            for y in &grid.row_y {
                Ui::draw_line(
                    content_left + grid.col_x.first().copied().unwrap_or(0.0),
                    origin + y,
                    content_left + grid.col_x.last().copied().unwrap_or(self.width),
                    origin + y,
                    1.0,
                    theme().border,
                );
            }
        }
        for (top, height, x) in &self.quote_bars {
            Ui::draw_rect(content_left + x, origin + top, 3.0, *height, theme().accent);
        }
        for pending in &self.pending_images {
            let top = origin + pending.top;
            if top > TOP_HEIGHT || top + pending.height < 0.0 {
                continue;
            }
            let x = content_left + pending.x;
            draw_image_placeholder(x, top, pending.width, pending.height, pending.downloading);
        }
        for placed in &self.placed_anims {
            let top = origin + placed.top;
            if top > TOP_HEIGHT || top + placed.height < 0.0 {
                continue;
            }
            let x = content_left + placed.x;
            let handle = self.anims.get(placed.handle);
            match handle {
                Some(anim) if anim.supported => {
                    if let Some(tex) = anim.still_tex {
                        Ui::media_draw(tex, x, top, placed.width, placed.height);
                    } else {
                        Ui::anim_draw(anim.id, x, top, placed.width, placed.height);
                    }
                }
                Some(anim) if anim.status == AnimStatus::Downloading => {
                    draw_image_placeholder(x, top, placed.width, placed.height, true);
                }
                Some(anim) if anim.status == AnimStatus::Loading => {
                    draw_image_placeholder(x, top, placed.width, placed.height, false);
                }
                Some(anim) if anim.status == AnimStatus::UnsupportedVideo => {
                    Ui::draw_rounded_rect(
                        x,
                        top,
                        placed.width,
                        placed.height,
                        6.0,
                        theme().surface_alt,
                    );
                    let center_x = x + placed.width / 2.0;
                    let center_y = top + placed.height / 2.0 - 6.0;
                    Ui::draw_triangle(
                        center_x - 8.0,
                        center_y - 10.0,
                        center_x - 8.0,
                        center_y + 10.0,
                        center_x + 10.0,
                        center_y,
                        theme().text_muted,
                    );
                    Ui::draw_text_centered(
                        center_x,
                        top + placed.height - 16.0,
                        0.36,
                        theme().text_muted,
                        tr("Unsupported video"),
                    );
                }
                _ => {
                    draw_image_placeholder(x, top, placed.width, placed.height, self.media_syncing);
                }
            }
        }
    }

    fn prepare_visible(&self, origin: f32, scale: f32, ruby_scale: f32) -> bool {
        for line in &self.lines {
            let top = origin + line.top;
            if top > TOP_HEIGHT || top + line.height < 0.0 || line.rule {
                continue;
            }
            if let Some(marker) = &line.marker {
                if !Ui::prepare_card_text(scale, marker) {
                    return false;
                }
            }
            for piece in &line.pieces {
                if let Some(marker) = &piece.pitch_marker {
                    if let PitchMarker::Accent(number) = marker {
                        if !Ui::prepare_card_text(scale * 0.62, &number.to_string()) {
                            return false;
                        }
                    }
                    continue;
                }
                let text_scale = scale
                    * piece.scale
                    * if piece.style.sub || piece.style.sup {
                        0.7
                    } else {
                        1.0
                    };
                if !Ui::prepare_card_text(text_scale, &piece.text) {
                    return false;
                }
                if let Some(reading) = &piece.ruby {
                    if !Ui::prepare_card_text(ruby_scale * piece.scale, reading) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn draw_pitch_marker(
        &self,
        marker: &PitchMarker,
        x: f32,
        text_top: f32,
        pitch_top: f32,
        width: f32,
        scale: f32,
    ) {
        let factor = self.font_scale;
        let bar_y = pitch_top - CARD_PITCH_GAP * factor;
        match marker {
            PitchMarker::High => {
                Ui::draw_line(x, bar_y, x + width, bar_y, 1.5, theme().pitch);
            }
            PitchMarker::Up => {
                let mid = x + width / 2.0;
                Ui::draw_line(x, bar_y + 4.0 * factor, mid, bar_y, 1.4, theme().pitch);
                Ui::draw_line(
                    mid,
                    bar_y,
                    x + width,
                    bar_y + 4.0 * factor,
                    1.4,
                    theme().pitch,
                );
            }
            PitchMarker::Down => {
                let mid = x + width / 2.0;
                Ui::draw_line(x, bar_y, mid, bar_y + 4.0 * factor, 1.4, theme().pitch);
                Ui::draw_line(
                    mid,
                    bar_y + 4.0 * factor,
                    x + width,
                    bar_y,
                    1.4,
                    theme().pitch,
                );
            }
            PitchMarker::Accent(number) => {
                let text = number.to_string();
                let text_scale = scale * 0.65;
                let text_width = Ui::get_card_text_width(text_scale, &text);
                let badge_h = 12.0 * factor;
                let badge_w = (text_width + 5.0 * factor).max(badge_h);
                let badge_x = x + (width - badge_w) / 2.0;
                let badge_y = text_top + 1.5 * factor;
                Ui::draw_rounded_rect(
                    badge_x,
                    badge_y,
                    badge_w,
                    badge_h,
                    badge_h * 0.5,
                    theme().border,
                );
                Ui::draw_rounded_rect(
                    badge_x + 1.0,
                    badge_y + 1.0,
                    badge_w - 2.0,
                    badge_h - 2.0,
                    (badge_h - 2.0) * 0.5,
                    theme().surface,
                );
                Ui::draw_card_text(
                    badge_x + (badge_w - text_width) / 2.0,
                    badge_y,
                    text_scale,
                    theme().text,
                    &text,
                    false,
                    false,
                );
            }
            PitchMarker::Graph(points) => {
                let height = CARD_PITCH_HEIGHT * factor;
                let mut previous = None;
                for point in points {
                    let px = x + point.0 * width;
                    let py = pitch_top - height + point.1 * height;
                    if let Some((last_x, last_y)) = previous {
                        Ui::draw_line(last_x, last_y, px, py, 1.4, theme().pitch);
                    }
                    previous = Some((px, py));
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_inlines(
        &self,
        inlines: &[Inline],
        marker: Option<String>,
        width: f32,
        font_scale: f32,
        block_scale: f32,
        indent: f32,
        align: TextAlign,
        bounds: Option<(f32, f32)>,
        scratch: &mut LayoutScratch<'_>,
        cursor: &mut f32,
        nominal: f32,
    ) {
        let scale = CARD_TEXT_SCALE * font_scale;
        let marker_width = marker
            .as_ref()
            .filter(|m| !m.is_empty())
            .map(|marker| Ui::get_card_text_width(scale, marker))
            .unwrap_or(0.0);
        let marker_offset = match marker.as_deref() {
            Some("") => 6.0 * font_scale,
            Some(_) => marker_width + 4.0 * font_scale,
            None => 0.0,
        };
        let avail_width = (width - indent).max(8.0);
        let metrics = CardMetrics {
            avail_width,
            font_scale,
            nominal,
            marker_offset,
            indent,
            align,
            bounds,
        };
        let mut draft = LineDraft::new(marker_offset, marker);
        let mut pending_space = false;
        let lines = &mut scratch.lines;
        for inline in inlines {
            match inline {
                Inline::Text { text, style } => {
                    let mut start = None;
                    for (index, ch) in text.char_indices() {
                        if ch.is_whitespace() {
                            if let Some(start) = start.take() {
                                self.place_word(
                                    &text[start..index],
                                    style,
                                    None,
                                    block_scale,
                                    metrics,
                                    &mut draft,
                                    &mut pending_space,
                                    lines,
                                    cursor,
                                );
                            }
                            pending_space = true;
                        } else if start.is_none() {
                            start = Some(index);
                        }
                    }
                    if let Some(start) = start {
                        self.place_word(
                            &text[start..],
                            style,
                            None,
                            block_scale,
                            metrics,
                            &mut draft,
                            &mut pending_space,
                            lines,
                            cursor,
                        );
                    }
                }
                Inline::Ruby {
                    base,
                    reading,
                    style,
                } => {
                    self.place_word(
                        base,
                        style,
                        Some(reading.clone()),
                        block_scale,
                        metrics,
                        &mut draft,
                        &mut pending_space,
                        lines,
                        cursor,
                    );
                }
                Inline::PitchWord {
                    base,
                    accent,
                    style,
                } => {
                    self.place_pitch_word(
                        base,
                        *accent,
                        style,
                        block_scale,
                        metrics,
                        &mut draft,
                        &mut pending_space,
                        lines,
                        cursor,
                    );
                }
                Inline::Marker(marker) => {
                    self.place_marker(
                        marker,
                        metrics,
                        &mut draft,
                        &mut pending_space,
                        lines,
                        cursor,
                    );
                }
                Inline::TypeInput => {
                    self.place_typebox(metrics, &mut draft, &mut pending_space, lines, cursor);
                }
                Inline::HintToggle { id, label } => {
                    self.place_hint(
                        *id,
                        label,
                        metrics,
                        &mut draft,
                        &mut pending_space,
                        lines,
                        cursor,
                    );
                }
                Inline::Media { path, .. } => {
                    self.place_anim(
                        path,
                        metrics,
                        &mut draft,
                        lines,
                        &mut scratch.placed,
                        cursor,
                    );
                }
                Inline::Image { src, max_w, max_h } => {
                    scratch.saw_img_tag = true;
                    if max_w.is_some_and(|w| w <= 20.0) && max_h.is_some_and(|h| h <= 20.0) {
                        continue;
                    }
                    if scratch.images.len() >= media_image_limit() {
                        continue;
                    }
                    if draft.has_content() || draft.marker.is_some() {
                        finish_line(&mut draft, lines, cursor, metrics, true);
                    }
                    let avail = metrics.avail_width.max(32.0);
                    if let Some(resolved) = resolve_image_path(scratch.image_paths, src) {
                        scratch.used_images.insert(resolved.to_owned());
                        let prev = scratch.images.len() + scratch.pending_images.len();
                        place_resolved_image(
                            resolved,
                            metrics.indent,
                            avail,
                            *max_w,
                            *max_h,
                            &mut scratch.images,
                            &mut scratch.pending_images,
                            cursor,
                            &mut scratch.busy,
                            scratch.media_syncing,
                        );
                        if scratch.images.len() + scratch.pending_images.len() > prev {
                            *cursor += scratch.block_gap;
                        }
                    } else {
                        place_pending_image(
                            metrics.indent,
                            avail,
                            scratch.media_syncing,
                            &mut scratch.pending_images,
                            cursor,
                        );
                        *cursor += scratch.block_gap;
                    }
                    pending_space = false;
                }
                Inline::Break => {
                    let force = !(draft.pieces.is_empty() && draft.marker.is_none());
                    finish_line(
                        &mut draft,
                        lines,
                        cursor,
                        metrics,
                        force || !lines.is_empty(),
                    );
                    pending_space = false;
                }
            }
        }
        if draft.has_content() || draft.marker.is_some() {
            finish_line(&mut draft, lines, cursor, metrics, true);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_word(
        &self,
        text: &str,
        style: &Style,
        ruby: Option<String>,
        block_scale: f32,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
    ) {
        if text.is_empty() {
            return;
        }
        let css_scale = style.scale.map(|s| s as f32 / 100.0).unwrap_or_else(|| {
            if style.pill.is_some() {
                0.86
            } else {
                1.0
            }
        });
        let eff_block_scale = block_scale * css_scale;
        if ruby.is_some() {
            let multiplier = eff_block_scale * script_multiplier(text);
            self.place_run(
                text,
                style,
                ruby,
                multiplier,
                metrics,
                draft,
                pending_space,
                lines,
                cursor,
            );
            return;
        }
        if let Some(accent) = style.pitch.accent {
            let mut clean = style.clone();
            clean.pitch = Default::default();
            self.place_pitch_word(
                text,
                accent,
                &clean,
                eff_block_scale,
                metrics,
                draft,
                pending_space,
                lines,
                cursor,
            );
            return;
        }
        if style.pill.is_some() {
            let multiplier = eff_block_scale * script_multiplier(text);
            self.place_run(
                text,
                style,
                None,
                multiplier,
                metrics,
                draft,
                pending_space,
                lines,
                cursor,
            );
            return;
        }
        for (start, end) in script_runs(text) {
            let run = &text[start..end];
            let multiplier = eff_block_scale
                * if is_cjk_text(run) {
                    CARD_CJK_SCALE
                } else {
                    1.0
                };
            self.place_run(
                run,
                style,
                None,
                multiplier,
                metrics,
                draft,
                pending_space,
                lines,
                cursor,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn place_pitch_word(
        &self,
        base: &str,
        accent: u8,
        style: &Style,
        block_scale: f32,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
    ) {
        let mut mora = -1i32;
        let mut chars = base.chars().peekable();
        while let Some(ch) = chars.next() {
            if is_nasal_marker(ch) {
                continue;
            }
            if !is_small_kana(ch) {
                mora += 1;
            }
            let current_mora = mora.max(0) as u8;
            let mut text = String::new();
            text.push(ch);
            while let Some(&next) = chars.peek() {
                if is_small_kana(next) {
                    text.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            let mut nasal = false;
            while let Some(&next) = chars.peek() {
                if is_nasal_marker(next) {
                    nasal = true;
                    chars.next();
                } else {
                    break;
                }
            }
            let high = if accent == 0 {
                current_mora >= 1
            } else if accent == 1 {
                current_mora == 0
            } else {
                current_mora >= 1 && current_mora < accent
            };
            let downstep = accent > 0 && current_mora + 1 == accent;
            let mut piece_style = style.clone();
            piece_style.pitch.high = high;
            piece_style.pitch.low = !high;
            piece_style.pitch.downstep = downstep;
            piece_style.pitch.nasal |= nasal;
            let multiplier = block_scale * script_multiplier(&text);
            self.place_run(
                &text,
                &piece_style,
                None,
                multiplier,
                metrics,
                draft,
                pending_space,
                lines,
                cursor,
            );
        }
    }

    fn place_marker(
        &self,
        marker: &PitchMarker,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
    ) {
        let factor = metrics.font_scale;
        let width = match marker {
            PitchMarker::High => 10.0 * factor,
            PitchMarker::Up | PitchMarker::Down => 7.0 * factor,
            PitchMarker::Accent(n) => {
                if *n >= 10 {
                    15.0 * factor
                } else {
                    13.0 * factor
                }
            }
            PitchMarker::Graph(_) => 30.0 * factor,
        };
        if draft.has_content() && draft.x + width > metrics.avail_width {
            finish_line(draft, lines, cursor, metrics, true);
        }
        let x = draft.x;
        draft.pieces.push(CardPiece {
            text: String::new(),
            style: Style::default(),
            x,
            width,
            base_width: width,
            ruby_width: 0.0,
            ruby: None,
            rise: 0.0,
            scale: 1.0,
            pitch_marker: Some(marker.clone()),
            hint: None,
            typebox: false,
        });
        draft.x += width;
        if matches!(
            marker,
            PitchMarker::High | PitchMarker::Up | PitchMarker::Down | PitchMarker::Graph(_)
        ) {
            draft.pitch_height = draft.pitch_height.max(CARD_PITCH_HEIGHT * factor);
        }
        *pending_space = false;
    }

    /// Lay out a type-answer input box showing the text typed so far.
    fn place_typebox(
        &self,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
    ) {
        let scale = CARD_TEXT_SCALE * metrics.font_scale;
        let text_width = Ui::get_card_text_width(scale, &self.typed);
        let min_width = 120.0 * metrics.font_scale;
        let width = (text_width + 14.0)
            .max(min_width)
            .min((metrics.avail_width - metrics.marker_offset).max(min_width));
        let gap = if draft.has_content() && *pending_space {
            self.space_width(metrics)
        } else {
            0.0
        };
        if draft.has_content() && draft.x + gap + width > metrics.avail_width {
            finish_line(draft, lines, cursor, metrics, true);
        }
        let x = draft.x + if draft.has_content() { gap } else { 0.0 };
        draft.pieces.push(CardPiece {
            text: self.typed.clone(),
            style: Style::default(),
            x,
            width,
            base_width: width,
            ruby_width: 0.0,
            ruby: None,
            rise: 0.0,
            scale: 1.0,
            pitch_marker: None,
            hint: None,
            typebox: true,
        });
        draft.x = x + width;
        *pending_space = false;
    }

    /// Lay out a hint toggle pill.
    #[allow(clippy::too_many_arguments)]
    fn place_hint(
        &self,
        id: u16,
        label: &str,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
    ) {
        let open = self.open_hints.contains(&id);
        let text = if open {
            format!("{label} ▾")
        } else {
            format!("{label} ▸")
        };
        let scale = CARD_TEXT_SCALE * metrics.font_scale;
        let width = Ui::get_card_text_width(scale, &text) + 16.0;
        let gap = if draft.has_content() && *pending_space {
            self.space_width(metrics)
        } else {
            0.0
        };
        if draft.has_content() && draft.x + gap + width > metrics.avail_width {
            finish_line(draft, lines, cursor, metrics, true);
        }
        let x = draft.x + if draft.has_content() { gap } else { 0.0 };
        draft.pieces.push(CardPiece {
            text,
            style: Style::default(),
            x,
            width,
            base_width: width,
            ruby_width: 0.0,
            ruby: None,
            rise: 0.0,
            scale: 1.0,
            pitch_marker: None,
            hint: Some(id),
            typebox: false,
        });
        draft.x = x + width;
        *pending_space = false;
    }

    /// Reserve a box for animated/video media, sized to the media aspect
    /// ratio (at most 360x200). Unsupported media gets a poster box.
    fn place_anim(
        &self,
        path: &str,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        lines: &mut Vec<CardLine>,
        placed: &mut Vec<PlacedAnim>,
        cursor: &mut f32,
    ) {
        if draft.has_content() || draft.marker.is_some() {
            finish_line(draft, lines, cursor, metrics, true);
        }
        let avail = metrics.avail_width.max(40.0);
        let handle = self.anims.iter().position(|anim| anim.path == path);
        let (width, height) = match handle.and_then(|index| self.anims.get(index)) {
            Some(anim) if anim.supported && anim.width > 0.0 && anim.height > 0.0 => {
                let fit = (avail / anim.width)
                    .min(200.0 / anim.height)
                    .min(4.0)
                    .max(0.05);
                (anim.width * fit, anim.height * fit)
            }
            Some(anim) if matches!(anim.status, AnimStatus::Downloading | AnimStatus::Loading) => {
                (180.0_f32.min(avail), 44.0)
            }
            _ => (160.0_f32.min(avail), 90.0),
        };
        let x = metrics.indent + (avail - width).max(0.0) / 2.0;
        placed.push(PlacedAnim {
            handle: handle.unwrap_or(usize::MAX),
            top: *cursor,
            x,
            width,
            height,
        });
        *cursor += height + CARD_BLOCK_GAP * metrics.font_scale * super::i18n::spacing_factor();
    }

    #[allow(clippy::too_many_arguments)]
    fn place_run(
        &self,
        text: &str,
        style: &Style,
        ruby: Option<String>,
        scale_multiplier: f32,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
    ) {
        let (width, base_width, ruby_width, ruby_height, rise) = self.measure_piece(
            text,
            style,
            ruby.as_deref(),
            metrics.font_scale,
            scale_multiplier,
        );
        let space_gap = if draft.has_content() && *pending_space {
            self.space_width(metrics)
        } else if draft.has_content()
            && style.pill.is_some()
            && draft.pieces.last().is_some_and(|p| p.style.pill.is_some())
        {
            3.0 * metrics.font_scale
        } else {
            0.0
        };
        let mut nominal_x = draft.x + space_gap;
        let mut ruby_shift = match (ruby.is_some(), draft.last_ruby_right) {
            (true, Some(previous_right)) if !draft.had_space_since_ruby => {
                Ui::ruby_collision_shift(true, previous_right, nominal_x, width, ruby_width)
            }
            _ => 0.0,
        };
        let mut placed_x = nominal_x + ruby_shift;
        if draft.has_content() && placed_x + width > metrics.avail_width {
            finish_line(draft, lines, cursor, metrics, true);
            nominal_x = draft.x;
            ruby_shift = 0.0;
            placed_x = draft.x;
        }
        let available = metrics.avail_width - placed_x;
        if ruby.is_none() && width > available {
            if draft.has_content() {
                finish_line(draft, lines, cursor, metrics, true);
                nominal_x = draft.x;
                ruby_shift = 0.0;
                placed_x = draft.x;
            }
            if width > metrics.avail_width - placed_x {
                self.place_split_text(
                    text,
                    style,
                    scale_multiplier,
                    metrics,
                    draft,
                    pending_space,
                    lines,
                    cursor,
                    ruby_height,
                );
                return;
            }
        }
        if ruby_shift > 0.0 {
            let directly_adjacent =
                draft.last_ruby_piece == Some(draft.pieces.len().saturating_sub(1));
            if !directly_adjacent {
                if let Some(previous_index) = draft.last_ruby_piece {
                    let start = previous_index + 1;
                    let end = draft.pieces.len();
                    let count = end.saturating_sub(start);
                    if count > 0 {
                        for index in start..end {
                            let shift =
                                ruby_shift * (index - previous_index) as f32 / (count + 1) as f32;
                            draft.pieces[index].x += shift;
                        }
                    }
                }
            }
            draft.x = nominal_x + ruby_shift;
        } else {
            draft.x = nominal_x;
        }
        let piece_x = draft.x;
        draft.pieces.push(CardPiece {
            text: text.to_owned(),
            style: style.clone(),
            x: piece_x,
            width,
            base_width,
            ruby_width,
            ruby,
            rise,
            scale: scale_multiplier,
            pitch_marker: None,
            hint: None,
            typebox: false,
        });
        draft.x += width;
        draft.ruby_height = draft.ruby_height.max(ruby_height);
        if rise < 0.0 {
            draft.upper = draft.upper.max(-rise);
        } else if rise > 0.0 {
            draft.lower = draft.lower.max(rise);
        }
        draft.max_scale = draft.max_scale.max(scale_multiplier);
        if style.pitch.high || style.pitch.downstep || style.pitch.upstep || style.pitch.nasal {
            draft.pitch_height = draft
                .pitch_height
                .max(CARD_PITCH_HEIGHT * metrics.font_scale * scale_multiplier.max(1.0));
        }
        if draft
            .pieces
            .last()
            .is_some_and(|piece| piece.ruby.is_some())
        {
            let ruby_right = piece_x + (width + ruby_width) * 0.5;
            draft.last_ruby_right = Some(
                draft
                    .last_ruby_right
                    .map_or(ruby_right, |previous| previous.max(ruby_right)),
            );
            draft.last_ruby_piece = Some(draft.pieces.len() - 1);
            draft.had_space_since_ruby = false;
        } else if *pending_space {
            draft.had_space_since_ruby = true;
        }
        *pending_space = false;
    }

    #[allow(clippy::too_many_arguments)]
    fn place_split_text(
        &self,
        text: &str,
        style: &Style,
        scale_multiplier: f32,
        metrics: CardMetrics,
        draft: &mut LineDraft,
        pending_space: &mut bool,
        lines: &mut Vec<CardLine>,
        cursor: &mut f32,
        ruby_height: f32,
    ) {
        let mut gap = if draft.has_content() && *pending_space {
            self.space_width(metrics)
        } else {
            0.0
        };
        for ch in text.chars() {
            let piece_scale = scale_multiplier;
            let mut buffer = [0u8; 4];
            let piece = ch.encode_utf8(&mut buffer);
            let (width, base_width, _, _, rise) =
                self.measure_piece(piece, style, None, metrics.font_scale, piece_scale);
            if draft.has_content() && draft.x + gap + width > metrics.avail_width {
                finish_line(draft, lines, cursor, metrics, true);
                gap = 0.0;
            }
            let x = draft.x + gap;
            gap = 0.0;
            draft.pieces.push(CardPiece {
                text: piece.to_owned(),
                style: style.clone(),
                x,
                width,
                base_width,
                ruby_width: 0.0,
                ruby: None,
                rise,
                scale: piece_scale,
                pitch_marker: None,
                hint: None,
                typebox: false,
            });
            draft.x = x + width;
            draft.ruby_height = draft.ruby_height.max(ruby_height);
            if rise < 0.0 {
                draft.upper = draft.upper.max(-rise);
            } else if rise > 0.0 {
                draft.lower = draft.lower.max(rise);
            }
            draft.max_scale = draft.max_scale.max(piece_scale);
            if style.pitch.high || style.pitch.downstep || style.pitch.upstep || style.pitch.nasal {
                draft.pitch_height = draft
                    .pitch_height
                    .max(CARD_PITCH_HEIGHT * metrics.font_scale * piece_scale.max(1.0));
            }
        }
        *pending_space = false;
    }

    fn measure_piece(
        &self,
        text: &str,
        style: &Style,
        ruby: Option<&str>,
        font_scale: f32,
        scale_multiplier: f32,
    ) -> (f32, f32, f32, f32, f32) {
        let scale = CARD_TEXT_SCALE * font_scale * scale_multiplier;
        let text_scale = scale * if style.sub || style.sup { 0.7 } else { 1.0 };
        let mut base_width = if style.mono {
            Ui::get_card_text_width_mono(text_scale, text)
        } else {
            Ui::get_card_text_width(text_scale, text)
        };
        if style.pitch.nasal {
            base_width += nasal_pad(text, font_scale, scale_multiplier);
        }
        let mut width = base_width;
        if style.bold {
            width += 0.7 * font_scale * scale_multiplier;
        }
        if style.pill.is_some() {
            let pad = if text.chars().count() <= 2 { 6.5 } else { 9.0 };
            width = (width + pad * font_scale).max(13.5 * font_scale);
        }
        let ruby_scale = CARD_TEXT_SCALE * font_scale * CARD_RUBY_SCALE * scale_multiplier;
        let ruby_width = ruby
            .map(|reading| Ui::get_card_text_width(ruby_scale, reading))
            .unwrap_or(0.0);
        let ruby_height = if ruby.is_some() {
            CARD_RUBY_HEIGHT * font_scale * scale_multiplier + 1.0
        } else {
            0.0
        };
        let rise = if style.sup {
            -0.35 * CARD_LINE_HEIGHT * font_scale * scale_multiplier
        } else if style.sub {
            0.35 * CARD_LINE_HEIGHT * font_scale * scale_multiplier
        } else {
            0.0
        };
        (width, base_width, ruby_width, ruby_height, rise)
    }

    fn space_width(&self, metrics: CardMetrics) -> f32 {
        let scale = CARD_TEXT_SCALE * metrics.font_scale;
        let width = Ui::get_card_text_width(scale, " ");
        if width <= 0.0 {
            4.0 * metrics.font_scale
        } else {
            width
        }
    }
}

fn finish_line(
    draft: &mut LineDraft,
    lines: &mut Vec<CardLine>,
    cursor: &mut f32,
    metrics: CardMetrics,
    force: bool,
) {
    if draft.pieces.is_empty() && draft.marker.is_none() && !force {
        return;
    }
    let scale = draft.max_scale.max(1.0);
    let height = metrics.nominal * scale
        + draft.ruby_height
        + draft.upper
        + draft.lower
        + draft.pitch_height;
    lines.push(CardLine {
        top: *cursor,
        height,
        ruby_height: draft.ruby_height,
        upper: draft.upper,
        width: draft.x.max(metrics.marker_offset),
        avail_width: metrics.avail_width,
        pitch_height: draft.pitch_height,
        marker: draft.marker.take(),
        pieces: std::mem::take(&mut draft.pieces),
        rule: false,
        indent: metrics.indent,
        align: metrics.align,
        bounds: metrics.bounds,
    });
    *cursor += height;
    draft.x = metrics.marker_offset;
    draft.ruby_height = 0.0;
    draft.upper = 0.0;
    draft.lower = 0.0;
    draft.max_scale = 1.0;
    draft.pitch_height = 0.0;
    draft.last_ruby_right = None;
    draft.last_ruby_piece = None;
    draft.had_space_since_ruby = false;
}

fn script_runs(text: &str) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    let mut cjk = None;
    for (index, ch) in text.char_indices() {
        let current = is_cjk_char(ch);
        match (start, cjk) {
            (None, _) => {
                start = Some(index);
                cjk = Some(current);
            }
            (Some(_), Some(previous)) if previous != current => {
                runs.push((start.unwrap(), index));
                start = Some(index);
                cjk = Some(current);
            }
            _ => {}
        }
    }
    if let Some(start) = start {
        runs.push((start, text.len()));
    }
    runs
}

fn script_multiplier(text: &str) -> f32 {
    if is_cjk_text(text) {
        CARD_CJK_SCALE
    } else {
        1.0
    }
}

fn is_cjk_text(text: &str) -> bool {
    text.chars().any(is_cjk_char)
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x303f
            | 0x3040..=0x30ff
            | 0x31f0..=0x31ff
            | 0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0xf900..=0xfaff
            | 0xff66..=0xff9f
            | 0x20000..=0x2fa1f
    )
}

fn is_nasal_marker(ch: char) -> bool {
    matches!(
        ch,
        '\u{309A}' | '\u{309C}' | '\u{FF9F}' | '\u{00B0}' | '\u{02DA}' | '\u{25CB}'
    )
}

fn has_dakuten(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            'ガ' | 'ギ' | 'グ' | 'ゲ' | 'ゴ' | 'が' | 'ぎ' | 'ぐ' | 'げ' | 'ご'
        )
    })
}

fn nasal_pad(text: &str, font_scale: f32, scale_multiplier: f32) -> f32 {
    let factor = if has_dakuten(text) { 6.0 } else { 5.0 };
    factor * font_scale * scale_multiplier
}

fn is_small_kana(ch: char) -> bool {
    matches!(
        ch,
        'ぁ' | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ゎ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | 'ヮ'
    )
}

fn resolve_block_align(content: &[Inline], default_align: TextAlign) -> TextAlign {
    for inline in content {
        let align = match inline {
            Inline::Text { style, .. }
            | Inline::Ruby { style, .. }
            | Inline::PitchWord { style, .. } => style.align,
            _ => TextAlign::Auto,
        };
        if align != TextAlign::Auto {
            return align;
        }
    }
    default_align
}

fn block_text(content: &[Inline]) -> String {
    let mut text = String::new();
    for inline in content {
        match inline {
            Inline::Text { text: value, .. } => text.push_str(value),
            Inline::Ruby { base, .. } | Inline::PitchWord { base, .. } => text.push_str(base),
            Inline::HintToggle { label, .. } => text.push_str(label),
            Inline::Marker(_) | Inline::TypeInput | Inline::Media { .. } | Inline::Image { .. } => {
            }
            Inline::Break => text.push(' '),
        }
    }
    text
}

fn is_metadata_block(content: &[Inline]) -> bool {
    let mut has_text = false;
    let mut all_small_or_muted_or_pill = true;
    for inline in content {
        if let Inline::Text { text, style } = inline {
            if !text.trim().is_empty() {
                has_text = true;
                if style.scale.is_none_or(|s| s >= 95) && !style.muted && style.pill.is_none() {
                    all_small_or_muted_or_pill = false;
                }
            }
        } else if matches!(inline, Inline::Ruby { .. } | Inline::PitchWord { .. }) {
            has_text = true;
            all_small_or_muted_or_pill = false;
        }
    }
    if has_text && all_small_or_muted_or_pill {
        return true;
    }
    let text = block_text(content);
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 10 {
        return false;
    }
    let mut has_digit = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if !(ch.is_ascii_punctuation() || ch.is_whitespace() || ch == '#' || ch == '★') {
            return false;
        }
    }
    has_digit
}

fn headword_multiplier(content: &[Inline]) -> f32 {
    let text = block_text(content);
    let count = text.chars().filter(|ch| !ch.is_whitespace()).count();
    if (1..=CARD_HEADWORD_MAX_CHARS).contains(&count) {
        CARD_HEADWORD_SCALE
    } else {
        1.0
    }
}

fn rgb_luma(rgb: [u8; 3]) -> i32 {
    (299 * rgb[0] as i32 + 587 * rgb[1] as i32 + 114 * rgb[2] as i32) / 1000
}

fn packed_rgb(packed: u32) -> [u8; 3] {
    [packed as u8, (packed >> 8) as u8, (packed >> 16) as u8]
}

fn blend_over(bg_packed: u32, fg: [u8; 3], alpha: u8) -> u32 {
    let bg = packed_rgb(bg_packed);
    let a = alpha as u16;
    let inv = 255 - a;
    rgba(
        ((fg[0] as u16 * a + bg[0] as u16 * inv) / 255) as u8,
        ((fg[1] as u16 * a + bg[1] as u16 * inv) / 255) as u8,
        ((fg[2] as u16 * a + bg[2] as u16 * inv) / 255) as u8,
        255,
    )
}

fn contrast_text_color(rgb: [u8; 3], bg_packed: u32, fallback: u32, muted: bool) -> u32 {
    let bg = packed_rgb(bg_packed);
    let mut out = if (rgb_luma(rgb) - rgb_luma(bg)).abs() < 36 {
        packed_rgb(fallback)
    } else {
        rgb
    };
    if muted {
        let blend = |a: u8, b: u8| -> u8 { ((a as u16 * 55 + b as u16 * 45) / 100) as u8 };
        out = [
            blend(out[0], bg[0]),
            blend(out[1], bg[1]),
            blend(out[2], bg[2]),
        ];
    }
    rgba(out[0], out[1], out[2], 255)
}

fn pill_text_color(
    explicit: Option<[u8; 3]>,
    pill: super::review_text::PillStyle,
    fallback: u32,
) -> u32 {
    if pill.bg_alpha >= 100 {
        let bg_luma = rgb_luma(pill.bg);
        if let Some(rgb) = explicit {
            if (rgb_luma(rgb) - bg_luma).abs() >= 45 {
                return rgba(rgb[0], rgb[1], rgb[2], 255);
            }
        }
        if bg_luma >= 145 {
            rgba(20, 20, 20, 255)
        } else {
            rgba(255, 255, 255, 255)
        }
    } else if let Some(rgb) = explicit {
        contrast_text_color(rgb, theme().bg_top, fallback, false)
    } else {
        fallback
    }
}

fn resolve_image_path<'a>(images: &'a [String], src: &str) -> Option<&'a str> {
    let target = image_name(src);
    let unescaped = target.replace("%20", " ");
    for path in images {
        let name = image_name(path);
        if name == target || name == unescaped || name.eq_ignore_ascii_case(target) {
            return Some(path.as_str());
        }
    }
    None
}

fn draw_image_placeholder(x: f32, y: f32, width: f32, height: f32, downloading: bool) {
    Ui::draw_rounded_rect(x, y, width, height, 6.0, theme().surface_alt);
    let label = if downloading {
        tr("Downloading image...")
    } else {
        tr("Loading image...")
    };
    Ui::fit_text(
        x + width / 2.0,
        y + height / 2.0 - 6.0,
        0.38,
        (width - 12.0).max(20.0),
        theme().text_muted,
        label,
    );
}

fn place_pending_image(
    indent: f32,
    avail_width: f32,
    downloading: bool,
    pending: &mut Vec<PendingImage>,
    cursor: &mut f32,
) {
    let width = 180.0_f32.min(avail_width);
    let height = 44.0;
    let x = indent + (avail_width - width).max(0.0) / 2.0;
    pending.push(PendingImage {
        top: *cursor,
        x,
        width,
        height,
        downloading,
    });
    *cursor += height;
}

#[allow(clippy::too_many_arguments)]
fn place_resolved_image(
    path: &str,
    indent: f32,
    avail_width: f32,
    max_w: Option<f32>,
    max_h: Option<f32>,
    out: &mut Vec<CardImage>,
    pending: &mut Vec<PendingImage>,
    cursor: &mut f32,
    busy: &mut bool,
    media_syncing: bool,
) {
    let (texture, image_w, image_h) = match Ui::media_image(path) {
        ImageLoad::Ready(texture, image_w, image_h) => (texture, image_w, image_h),
        ImageLoad::Missing => {
            let diag = super::media_diag(path);
            super::log_media_once(
                &format!("image|{path}|{diag}"),
                &format!("IMAGE load fail file={} {diag}", image_name(path)),
            );
            if media_syncing || diag == "missing" {
                place_pending_image(indent, avail_width, media_syncing, pending, cursor);
            }
            return;
        }
        ImageLoad::Busy => {
            *busy = true;
            place_pending_image(indent, avail_width, false, pending, cursor);
            return;
        }
    };
    if image_w <= 0 || image_h <= 0 {
        return;
    }
    let max_width = max_w
        .unwrap_or(avail_width - 8.0)
        .min(avail_width - 8.0)
        .max(16.0);
    let max_height = max_h
        .unwrap_or(TOP_HEIGHT - 60.0)
        .min(TOP_HEIGHT - 60.0)
        .max(16.0);
    let max_up = if image_w <= 36 && image_h <= 36 {
        1.2
    } else {
        4.0
    };
    let scale = (max_width / image_w as f32)
        .min(max_height / image_h as f32)
        .min(max_up);
    let draw_w = image_w as f32 * scale;
    let draw_h = image_h as f32 * scale;
    let x = indent + (avail_width - draw_w).max(0.0) / 2.0;
    out.push(CardImage {
        texture,
        top: *cursor,
        x,
        width: draw_w,
        height: draw_h,
    });
    *cursor += draw_h;
}

/// Plain text of a table cell for width measurement.
fn cell_text(content: &[Inline]) -> String {
    block_text(content)
}

/// Hint ids in document order (toggles and bodies, deduplicated).
fn collect_hint_ids(blocks: &[Block]) -> Vec<u16> {
    fn walk(blocks: &[Block], ids: &mut Vec<u16>) {
        for block in blocks {
            match block {
                Block::Paragraph(inlines) | Block::Section(inlines) => {
                    for inline in inlines {
                        if let Inline::HintToggle { id, .. } = inline {
                            if !ids.contains(id) {
                                ids.push(*id);
                            }
                        }
                    }
                }
                Block::ListItem { content, .. } => {
                    for inline in content {
                        if let Inline::HintToggle { id, .. } = inline {
                            if !ids.contains(id) {
                                ids.push(*id);
                            }
                        }
                    }
                }
                Block::Table { rows } => {
                    for row in rows {
                        for cell in row {
                            for inline in &cell.content {
                                if let Inline::HintToggle { id, .. } = inline {
                                    if !ids.contains(id) {
                                        ids.push(*id);
                                    }
                                }
                            }
                        }
                    }
                }
                Block::Hint { id, content } => {
                    if !ids.contains(id) {
                        ids.push(*id);
                    }
                    walk(content, ids);
                }
                Block::Quote(inner) | Block::Callout { content: inner, .. } => walk(inner, ids),
                Block::Code { .. } | Block::Rule => {}
            }
        }
    }
    let mut ids = Vec::new();
    walk(blocks, &mut ids);
    ids
}

/// `(path, autoplay, loop_)` triples of every media box in document order.
fn collect_media<'a>(blocks: &'a [Block], out: &mut Vec<(String, bool, bool)>) {
    fn walk_inlines(inlines: &[Inline], out: &mut Vec<(String, bool, bool)>) {
        for inline in inlines {
            if let Inline::Media {
                path,
                autoplay,
                loop_,
                ..
            } = inline
            {
                out.push((path.clone(), *autoplay, *loop_));
            }
        }
    }
    for block in blocks {
        match block {
            Block::Paragraph(inlines) | Block::Section(inlines) => walk_inlines(inlines, out),
            Block::ListItem { content, .. } => walk_inlines(content, out),
            Block::Table { rows } => {
                for row in rows {
                    for cell in row {
                        walk_inlines(&cell.content, out);
                    }
                }
            }
            Block::Hint { content, .. } => collect_media(content, out),
            Block::Quote(inner) | Block::Callout { content: inner, .. } => {
                collect_media(inner, out)
            }
            Block::Code { .. } | Block::Rule => {}
        }
    }
}

/// Lay out a `<pre>` code block: rounded background, monospace, no wrapping.
fn layout_code(
    text: &str,
    indent: f32,
    font_scale: f32,
    nominal: f32,
    codes: &mut Vec<PlacedCode>,
    cursor: &mut f32,
) {
    let mut lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
    if lines.len() > 1 && lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    let pad = 4.0 * font_scale;
    let height = pad * 2.0 + lines.len() as f32 * nominal;
    codes.push(PlacedCode {
        top: *cursor,
        height,
        indent,
        lines,
    });
    *cursor += height;
}

fn is_animated_image(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(), "gif" | "webp")
}

fn resolve_anim_disk_path(path: &str) -> Option<String> {
    let name = path
        .rsplit(|ch| ch == '/' || ch == '\\')
        .next()
        .unwrap_or(path);
    anki::media::files::locate_existing(std::path::Path::new(super::backend::MEDIA_DIR), name)
        .map(|found| found.to_string_lossy().into_owned())
}
