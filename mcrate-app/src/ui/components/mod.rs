//! Готовые блоки экранов, собранные из виджетов `widgets/`: шапки и списки-переходов.
//! Один и тот же по смыслу блок строится здесь один раз, а не копируется по экранам.

mod confirm_dialog;
mod empty_state;
mod nav_list;
mod screen_header;
mod split_page;
mod tab_strip;
mod text_dialog;
mod title_scroll;
mod token_dialog;
mod track_list;

pub(super) use confirm_dialog::{ConfirmDialog, DialogChoice, confirm_dialog, fading_modal_card, modal_card};
pub(super) use empty_state::{EmptyText, empty_state, empty_state_top_space, empty_state_with};
pub(super) use nav_list::nav_list;
pub(super) use screen_header::{
    FLAT_HEADER_H, HEADER_ROW_H, TitleRow, back_header, bleed_under_header, column_search_row, corner_title, draw_header_in,
    flat_back_header, reserve_header, screen_title, title_search_row,
};
pub(super) use split_page::{SIDE_COVER_SIZE, SplitPage, main_column_left, side_center_x, split_is_wide, split_page};
pub(super) use tab_strip::{
    GlassTabsSlot, TAB_HEIGHT, Tab, TabsField, clear_tab_slots, ease_in_out, floating_tab_strip, paint_glass_tab_strip, pinned_tab_strip,
    tab_strip, take_tab_slots,
};
pub(super) use text_dialog::{NAME_MAX_CHARS, TextDialog, text_dialog};
pub(super) use title_scroll::{narrow_title_shown, title_scroll_page};
pub(super) use token_dialog::{TokenDialog, token_dialog};
pub(super) use track_list::{badged_track_list, same_track_as, track_list};
