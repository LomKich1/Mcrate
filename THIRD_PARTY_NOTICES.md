# Сторонние компоненты

## Material Symbols (шрифт иконок)
- Автор: Google. Лицензия: Apache License 2.0 — https://www.apache.org/licenses/LICENSE-2.0
- Источник шрифта: https://github.com/google/material-design-icons
- Подключён через крейт `egui_material_icons` (лицензия MIT) — https://github.com/lucasmerlin/hello_egui
- Шрифт вшит в исполняемый файл Mcrate без изменений; используется в теме Material 3.

## Open Sans (шрифт текста Material 3)
- Автор: The Open Sans Project Authors (Google). Лицензия: Apache License 2.0 — https://www.apache.org/licenses/LICENSE-2.0
- Источник: https://github.com/googlefonts/opensans
- Файлы `mcrate-app/assets/fonts/OpenSans-Regular.ttf` и `OpenSans-Medium.ttf` вшиты в исполняемый файл без изменений; используются в теме Material 3.

## Fluent UI System Icons (Liquid Glass)
- Автор: Microsoft. Лицензия: MIT — https://github.com/microsoft/fluentui-system-icons/blob/main/LICENSE.
- Репозиторий: https://github.com/microsoft/fluentui-system-icons (глифы Filled и Regular).
- Подключены через `iconflow` (MIT — https://github.com/FerrisMind/iconflow/blob/main/LICENSE), пакет `pack-fluentui`; в egui регистрируется только масштабируемое семейство `Fluent UI Regular Resizable`.
- В Liquid Glass всё залито, кроме «Повтор» и пустого сердца (контур); в Material 3 остаются Material Symbols.

## Цветовые темы
Цвета готовых тем (Тёмная, Светлая, Монохром, Эмбермайр и другие) перенесены из проекта
LomKich1/sheduleappreload (ui/theme/AppTheme.kt) — проект того же автора.

## egui_glass (Liquid Glass для egui)
- Лицензия: MIT. Источник: https://crates.io/crates/egui_glass (репозиторий heonny/egui-glass).
- В проекте лежит изменённая копия `vendor/egui_glass` (список изменений в `vendor/egui_glass/MCRATE.md`).

## Индикатор загрузки Material 3 Expressive
- `mcrate-app/src/ui/widgets/loading_indicator/` портирован из `frust-material` (`loading_indicator.rs`, `shapes/*`, https://github.com/frust-rs/frust). Тот, в свою очередь, основан на Dart-пакете `material_new_shapes` (MIT, Agbama Gifted) и AndroidX `graphics-shapes` / Compose Material3 `LoadingIndicator.kt`, `MaterialShapes.kt` (Apache License 2.0, © The Android Open Source Project).
- Перенесены алгоритмы `RoundedPolygon` и `Morph`, координаты фигур и параметры анимации. Лицензию самого `frust-material` проверьте и допишите сюда перед публикацией.

## egui-winit
- Лицензия: MIT OR Apache-2.0. Источник: https://crates.io/crates/egui-winit (репозиторий emilk/egui).
- В проекте лежит копия `vendor/egui-winit` с одной правкой (список изменений в `vendor/egui-winit/MCRATE.md`).

## Roboto Bold

`mcrate-app/assets/fonts/Roboto-Bold.ttf`, © Google, Apache License 2.0
(https://github.com/googlefonts/roboto-2).
