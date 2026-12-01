# Изменения Mcrate в egui-winit 0.37.0

Исходник: https://crates.io/crates/egui-winit (MIT OR Apache-2.0). Подключён через `[patch.crates-io]` в корневом `Cargo.toml`.

Что изменено:
- `src/lib.rs`, `create_winit_window_attributes`: `with_undecorated_shadow` просят, только если вьюпорт не задал `with_has_shadow(false)`. Оригинал просит тень для каждого окна без декораций: winit тогда оставляет стили `WS_CAPTION | WS_BORDER` и в `WM_NCCALCSIZE` сдвигает клиентскую область на 1 пиксель, а Windows 11 рисует системную тень и обводку. Окну меню трея (`ui/tray_menu.rs`) это не нужно. Остальные окна не затронуты: без `has_shadow` поведение прежнее.

При обновлении `eframe` до другой версии `egui-winit` копию надо обновить и правку повторить (или убрать, если апстрим даст такую настройку).
