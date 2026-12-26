//! «Поделиться» и «Скопировать ссылку» для трека и плейлиста.

use egui::{Context, Modal, RichText};
use mcrate_core::{ProviderKind, Track};
use mcrate_providers::Page;

use super::track_menu::{m3_frame, menu_item};
use crate::app::McrateApp;
use crate::icons::Icon;
use crate::theme::{TextRole, Theme};

/// Откуда взять ссылку.
pub(crate) enum ShareLink {
    Ready(String),
    /// Спросить у SoundCloud страницу трека или плейлиста.
    Page {
        playlist: bool,
        id: String,
    },
    /// Ссылки нет (свой плейлист): делимся текстом.
    None,
}

pub(crate) struct Share {
    pub title: String,
    pub link: ShareLink,
    /// Что копировать, если ссылки нет.
    pub text: String,
    /// «Скопировать ссылку»: окно не показываем.
    pub copy_only: bool,
}

/// Есть ли у трека страница, на которую можно сослаться.
pub(crate) fn has_link(track: &Track) -> bool {
    matches!(track.provider, ProviderKind::SoundCloud | ProviderKind::YoutubeMusic)
}

pub(crate) fn track_share(track: &Track, copy_only: bool) -> Share {
    let link = match track.provider {
        ProviderKind::YoutubeMusic => ShareLink::Ready(format!("https://music.youtube.com/watch?v={}", track.id)),
        ProviderKind::SoundCloud => ShareLink::Page { playlist: false, id: track.id.clone() },
        _ => ShareLink::None,
    };
    let title = format!("{} — {}", track.artists.join(", "), track.title);
    Share { text: title.clone(), title, link, copy_only }
}

/// Адрес с параметрами: всё, кроме букв и цифр латиницы, кодируется процентами.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") })
        .collect()
}

impl McrateApp {
    /// Каждый кадр: дожидается ссылки, затем копирует её или показывает окно.
    pub(crate) fn show_share(&mut self, ctx: &Context, theme: &Theme) {
        let Some(share) = &mut self.share else { return };
        if let ShareLink::Page { playlist, id } = &share.link {
            match self.ctl.page_info(*playlist, id) {
                Some(Page::Loading) => return,
                Some(Page::Ready(info)) => share.link = info.url.map_or(ShareLink::None, ShareLink::Ready),
                Some(Page::Failed(why)) => {
                    self.ctl.download_status = Some(format!("Не удалось получить ссылку: {why}"));
                    self.share = None;
                    return;
                }
                None => share.link = ShareLink::None,
            }
        }
        let url = match &share.link {
            ShareLink::Ready(url) => Some(url.clone()),
            _ => None,
        };
        if share.copy_only {
            self.ctl.download_status = Some(match url {
                Some(url) => {
                    ctx.copy_text(url);
                    "Ссылка скопирована".to_owned()
                }
                None => "У этого трека нет ссылки".to_owned(),
            });
            self.share = None;
            return;
        }
        let mut close = false;
        let mut copied = None;
        let modal = Modal::new(egui::Id::unique("share_dialog")).frame(m3_frame(theme)).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.vertical_centered(|ui| {
                ui.add_space(8.0);
                ui.label(RichText::new("Поделиться").size(theme.text_size(TextRole::TitleLarge)).strong());
                ui.add_space(8.0);
            });
            if let Some(url) = &url {
                let (link, text) = (encode(url), encode(&share.title));
                let services = [
                    ("Telegram", format!("https://t.me/share/url?url={link}&text={text}")),
                    ("ВКонтакте", format!("https://vk.com/share.php?url={link}&title={text}")),
                    ("WhatsApp", format!("https://wa.me/?text={text}%20{link}")),
                ];
                for (name, target) in services {
                    if menu_item(ui, theme, Icon::Share, name) {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(target));
                        close = true;
                    }
                }
                if menu_item(ui, theme, Icon::Link, "Скопировать ссылку") {
                    copied = Some((url.clone(), "Ссылка скопирована"));
                }
            } else if menu_item(ui, theme, Icon::Link, "Скопировать текстом") {
                copied = Some((share.text.clone(), "Скопировано"));
            }
        });
        if let Some((text, message)) = copied {
            ctx.copy_text(text);
            self.ctl.download_status = Some(message.to_owned());
            close = true;
        }
        if close || modal.should_close() {
            self.share = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_parameters_are_percent_encoded() {
        assert_eq!(encode("a b&c=я"), "a%20b%26c%3D%D1%8F");
    }
}
