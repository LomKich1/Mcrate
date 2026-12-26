//! Общие виджеты. Рисуются вручную (painter), цвета берут из темы,
//! поэтому выглядят правильно и в Material 3, и в Liquid Glass.
//!
//! Файлы по смыслу: кнопки, поиск, навигация, ползунок, подсветка, нажатие, обложки, обратная связь, строка трека.

mod buttons;
mod cover;
mod cover_images;
mod download_icon;
pub(crate) use download_icon::{BUTTON_PRESS_SECS, LikedButtonState, paint_liked_download_button};
mod sync_button;
pub(crate) use sync_button::paint_sync_button;
mod feedback;
mod glide;
mod loading_indicator;
mod play_pause;
mod press;
mod press_content;
mod search;
mod search_glass;
mod search_text;
mod segment;
mod selectable;
mod skip;
mod slider;
mod text;
mod track_columns;
mod track_links;
mod track_row;
mod wavy_bar;

pub(crate) use buttons::{
    ButtonKind, IconButton, dialog_button, glass_icon_button, icon_button, like_button, pill_button, pill_button_width, place_at,
};
pub(crate) use cover::{artist_avatar, collage_sample, cover_tile, loading_outline, playlist_cover, remote_cover, track_cover, track_cover_shaped};
pub(crate) use cover_images::{edge_colors, install as install_cover_hub, paint_image, paint_remote_image, paint_track_image};
pub(crate) use feedback::{error_banner, loading_indicator};
pub(crate) use glide::{glide_begin, glide_end};
pub(super) use press::{press_button, press_progress, press_rect};
pub(super) use press_content::{PressShift, press_content, press_layout};
pub(crate) use search::{search_bar_fixed, search_height};
pub(crate) use search_glass::{clear_slots as clear_glass_search_slots, paint_glass_search, take_slots as take_glass_search_slots};
pub(crate) use segment::{SegmentPos, apply_list_gap, plate_shape, pressed_radius, segment_gap, segment_radius, segment_shape, snap_plate};
pub(crate) use selectable::{SelectableText, selectable_galley};
pub(super) use slider::smooth_rect;
pub(crate) use slider::{seek_bar, slider_bar};
pub(crate) use text::elided;
pub(crate) use track_columns::{ColumnSpec, RowCells, track_columns_header};
pub(crate) use track_links::{
    ArtistLinks, LinkRequest, TitleLink, album_or_single, artist_links, artist_ref_for_name, request_link, take_link, title_link,
};
pub(crate) use track_row::{COVER_SCRIM_ALPHA, RowPlayback, row_hover, track_row, track_row_with_columns, track_row_with_provider_badge};
