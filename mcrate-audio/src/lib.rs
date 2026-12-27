//! mcrate-audio: воспроизведение звука. Обёртка над rodio,
//! чтобы остальной проект не зависел от деталей библиотеки.

pub mod queue;
pub use queue::{PlayQueue, QueueSnapshot, RepeatMode}; // чтобы писать mcrate_audio::PlayQueue
pub mod engine;
pub use engine::{PlaybackEngine, PlaybackEvent, PlaybackState};
pub use stream_cache::CacheStats;
mod crossfade; // кроссфейд: кривые и ход фейда (внутренний)
mod gain; // усиление нормализации на уровне источника: у каждого трека своё (внутренний)
mod growing_file; // чтение файла, который ещё докачивается (внутренний)
mod loudness; // измерение громкости трека по EBU R128 (внутренний)
mod normalize;
mod queue_persist; // очередь движка <-> вид для файла (внутренний) // нормализация громкости: настройки, усиление, плавная смена
pub use normalize::{DEFAULT_TARGET_LUFS, PlaybackSettings};
mod stitch; // бесшовный стык: учёт треков, дописанных в очередь деки (внутренний)
mod stream_cache; // кэш скачанных онлайн-треков (внутренний, наружу не торчит)
mod visualizer; // неблокирующий анализатор аудио для визуализатора
pub mod volume; // ползунок громкости и выключение звука
pub use visualizer::{VISUALIZER_POINTS, VisualizerFrame};
pub use volume::{DEFAULT_VOLUME, VOLUME_CURVE_POWER, Volume, gain_for};

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

// Decoder  = превращает файл (mp3/flac/...) в поток звуковых данных
// Player   = очередь воспроизведения: пауза, громкость, перемотка
// MixerDeviceSink = «выход на звуковую карту»; пока он жив, звук играет
// Source   = трейт, который даёт методы вроде total_duration() (длина трека)
use mcrate_net::{Available, DownloadProgress};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use thiserror::Error;

use crate::crossfade::Fade;
use crate::gain::{GainSource, TrackGain};
use crate::growing_file::{GrowingFile, HEADER_LEN};
use crate::stitch::{CancelSource, Stitch};
use crate::visualizer::{AnalyzedSource, VisualizerFeed};

#[derive(Debug, Error)]
pub enum AudioError {
    // #[from] = автоматическое превращение чужой ошибки в нашу при использовании `?`
    #[error("не удалось открыть файл: {0}")]
    Io(#[from] std::io::Error),
    #[error("не удалось открыть звуковое устройство: {0}")]
    Device(#[from] rodio::DeviceSinkError),
    #[error("не удалось декодировать файл (формат не поддерживается или файл повреждён): {0}")]
    Decode(#[from] rodio::decoder::DecoderError),
    #[error("перемотка не удалась: {0}")]
    Seek(#[from] rodio::source::SeekError),
    #[error("ошибка движка воспроизведения: {0}")]
    Engine(String),
}

/// Одна «дека» (отсек): свой `Player` на общем выходе и свой докачиваемый файл.
/// Деки две: пока одна играет, во вторую можно заранее подготовить следующий трек
/// (предзагрузка) и потом переключиться на него без паузы или наложить кроссфейдом.
struct Deck {
    player: Player,
    /// Усиление нормализации для трека в этой деке. Ручка вшита в источник (`GainSource`):
    /// громкость `Player` это ползунок пользователя, а усиление трека живёт здесь. Не сбрасывается
    /// при очистке деки: движок выставляет его ДО запуска нового трека, чтобы первые такты
    /// звучали как надо.
    gain: Mutex<TrackGain>,
    /// Учёт треков, дописанных в очередь этой деки для бесшовного стыка (см. `stitch.rs`).
    stitch: Mutex<Stitch>,
    /// Some(...) = в деке играет файл, который ещё докачивается (см. `play_stream`).
    stream: Mutex<Option<StreamCtx>>,
}

impl Deck {
    fn new(sink: &MixerDeviceSink) -> Self {
        Self {
            player: Player::connect_new(sink.mixer()),
            gain: Mutex::new(TrackGain::new(1.0)),
            stitch: Mutex::new(Stitch::default()),
            stream: Mutex::new(None),
        }
    }

    /// Доступ к данным докачиваемого файла. Если другой поток упал с паникой, держа замок,
    /// данные всё равно годятся.
    fn ctx(&self) -> MutexGuard<'_, Option<StreamCtx>> {
        self.stream.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ручка усиления играющего трека. На стыке её заменяет ручка следующего трека (`reconcile`).
    fn gain(&self) -> TrackGain {
        self.gain.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn stitch(&self) -> MutexGuard<'_, Stitch> {
        self.stitch.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Сверить учёт дописанных треков с очередью `Player`. Если очередь уже перешла на
    /// дописанный трек, он становится играющим: его усиление становится усилением деки, а данные
    /// докачиваемого файла прошлого трека (смещение для перемотки) больше не относятся к деке.
    fn reconcile(&self) {
        let promoted = self.stitch().reconcile(self.player.len());
        if let Some(gain) = promoted {
            *self.gain.lock().unwrap_or_else(|e| e.into_inner()) = gain;
            *self.ctx() = None;
        }
    }

    /// Поставить источник в очередь деки: сначала анализатор спектра (он видит исходный звук),
    /// затем усиление нормализации, затем громкость `Player` (ползунок).
    fn append<S>(&self, source: S, visualizer: &VisualizerFeed)
    where
        S: Source<Item = f32> + Send + 'static,
    {
        self.player.append(GainSource::new(AnalyzedSource::new(source, visualizer.clone()), self.gain()));
    }

    /// Убрать из деки всё, что в ней есть (заодно ставит её на паузу).
    fn clear(&self) {
        if let Some(ctx) = self.ctx().take() {
            // clear у rodio ждёт звуковой поток, а тот может ждать новых байтов.
            ctx.cancel.store(true, Ordering::Relaxed);
        }
        self.stitch().reset(); // дописанные треки уйдут вместе с очередью
        self.player.clear();
    }
}

pub struct AudioPlayer {
    // Порядок полей важен: Rust удаляет поля сверху вниз.
    // Сначала удаляем деки (плееры), потом устройство вывода.
    decks: [Deck; 2],
    /// Номер активной деки (0 или 1): та, что сейчас «играет». Вторая (простаивающая)
    /// держит предзагруженный следующий трек на паузе или пуста.
    active: AtomicUsize,
    /// Ползунок громкости пользователя (биты `f32`). Нужен самому плееру: во время кроссфейда
    /// громкость каждой деки = ползунок × кривая фейда.
    slider: AtomicU32,
    /// Идущий кроссфейд. Пока он идёт, активная дека это ПРИХОДЯЩИЙ трек, а простаивающая
    /// (`idle_deck`) ещё доигрывает УХОДЯЩИЙ.
    fade: Mutex<Option<Fade>>,
    visualizer: VisualizerFeed,
    _sink: MixerDeviceSink, // `_` в начале = «поле нужно, чтобы жить, но мы его не читаем»
}

/// Всё, что нужно, чтобы заново открыть докачиваемый файл (для перемотки).
#[derive(Clone)]
struct StreamCtx {
    part: PathBuf,
    dest: PathBuf,
    progress: DownloadProgress,
    /// Подсказка формата для декодера (расширение итогового файла).
    hint: Option<String>,
    mp4: bool,
    /// У каждого декодера свой флаг, а прогресс скачивания общий.
    cancel: Arc<AtomicBool>,
    /// С какого места трека начался текущий декодер: `Player` считает позицию от начала
    /// своего источника, а после пересборки источник начинается не с нуля.
    offset: Duration,
}

/// Декодер уже прочёл первый блок в новой позиции: можно передать его звуковому потоку.
struct PreparedSeek {
    ctx: StreamCtx,
    source: rodio::source::Buffered<Decoder<GrowingFile>>,
}

impl StreamCtx {
    /// Для MP4 перематываем только вперёд от начала. У остальных форматов даже успешный
    /// try_seek может лишь переставить указатель за скачанные байты: buffered дожидается
    /// первого блока звука, не теряя его и не полагаясь на оценку длины по размеру файла.
    fn prepare_seek(mut self, pos: Duration, cancel: Arc<AtomicBool>) -> Result<PreparedSeek, AudioError> {
        self.cancel = cancel;
        self.offset = pos;
        let reader = GrowingFile::open(&self.part, &self.dest, self.progress.clone())?.with_cancel(self.cancel.clone());
        let mut decoder = build_stream_decoder(reader, self.mp4, self.hint.as_deref())?;
        decoder.try_seek(pos)?;
        let source = decoder.buffered();
        if source.is_exhausted() && !self.progress.is_finished() {
            return Err(AudioError::Engine("нет данных для перемотки".to_string()));
        }
        Ok(PreparedSeek { ctx: self, source })
    }
}

impl AudioPlayer {
    /// Открывает звуковое устройство по умолчанию (то, что выбрано в Windows).
    pub fn new() -> Result<Self, AudioError> {
        Self::with_visualizer(VisualizerFeed::new())
    }

    /// Внутренний конструктор: движок передаёт общий атомарный буфер UI и аудиопотоку.
    pub(crate) fn with_visualizer(visualizer: VisualizerFeed) -> Result<Self, AudioError> {
        let mut sink = DeviceSinkBuilder::open_default_sink()?;
        sink.log_on_drop(false); // не печатать предупреждение при закрытии
        let decks = [Deck::new(&sink), Deck::new(&sink)]; // обе деки подключены к «выходу»
        Ok(Self {
            decks,
            active: AtomicUsize::new(0),
            slider: AtomicU32::new(1.0f32.to_bits()),
            fade: Mutex::new(None),
            visualizer,
            _sink: sink,
        })
    }

    fn active_index(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    /// Дека, которая играет сейчас: все обычные методы (пауза, позиция, перемотка...) работают с ней.
    fn active_deck(&self) -> &Deck {
        &self.decks[self.active_index()]
    }

    /// Вторая дека: сюда готовится следующий трек.
    fn idle_deck(&self) -> &Deck {
        &self.decks[1 - self.active_index()]
    }

    /// Открывает файл и ставит его в `deck` (старое содержимое деки убирается, дека на паузе).
    /// Если файл не открылся, дека остаётся как была.
    fn install_file(&self, deck: &Deck, path: &Path) -> Result<Option<Duration>, AudioError> {
        let file = File::open(path)?;
        let decoder = Decoder::try_from(file)?; // сам определяет формат по содержимому
        let total = decoder.total_duration();

        deck.clear(); // убрать предыдущий трек; это обычный файл, а не докачиваемый
        deck.append(decoder, &self.visualizer); // анализатор видит исходный звук
        Ok(total)
    }

    /// То же для файла, который ещё докачивается (подробности и про MP4 см. `play_stream`).
    fn install_stream(&self, deck: &Deck, part: &Path, dest: &Path, progress: &DownloadProgress) -> Result<Option<Duration>, AudioError> {
        // Подождать первые байты: по ним определяется формат
        match progress.wait_for_bytes(HEADER_LEN as u64, STREAM_START_TIMEOUT) {
            Available::Data(_) => {}
            Available::Eof => return Err(AudioError::Engine("загруженный файл пуст".to_string())),
            Available::Failed(message) => return Err(AudioError::Engine(format!("загрузка не удалась: {message}"))),
            Available::Cancelled => return Err(AudioError::Engine("загрузка отменена".to_string())),
            Available::Timeout => return Err(AudioError::Engine("данные не приходят".to_string())),
        }
        let hint = dest.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        let cancel = Arc::new(AtomicBool::new(false));
        let reader = GrowingFile::open(part, dest, progress.clone())?.with_cancel(cancel.clone());
        let mp4 = reader.looks_like_mp4();
        let decoder = build_stream_decoder(reader, mp4, hint.as_deref())?;
        let total = decoder.total_duration();

        deck.clear();
        *deck.ctx() = Some(StreamCtx {
            part: part.to_path_buf(),
            dest: dest.to_path_buf(),
            progress: progress.clone(),
            hint,
            mp4,
            cancel,
            offset: Duration::ZERO,
        });
        deck.append(decoder, &self.visualizer);
        Ok(total)
    }

    /// Запускает файл. Возвращает длину трека (Option: у некоторых форматов она неизвестна).
    /// Это «играть ЭТО прямо сейчас»: предзагруженный следующий трек выбрасывается
    /// (он готовился для другого порядка событий).
    pub fn play_file(&self, path: &Path) -> Result<Option<Duration>, AudioError> {
        let deck = self.active_deck();
        let total = self.install_file(deck, path)?;
        self.discard_preloaded();
        self.visualizer.clear();
        deck.player.play(); // снять паузу
        Ok(total)
    }

    /// Запускает файл, который ещё докачивается (играть, пока качается).
    ///
    /// `part` = имя, под которым файл растёт; `dest` = итоговое имя (после докачки `part`
    /// переименовывают в `dest`, поэтому открываем что найдётся). `progress` сообщает, сколько
    /// байт уже записано. Вызывать, когда уже скачан запас (несколько сотен КБ): пока декодер
    /// определяет формат, он читает начало файла и будет ждать недостающие байты.
    ///
    /// Если загрузка уже закончилась, это то же, что `play_file(dest)`.
    ///
    /// Про формат: у MP4 (в нём SoundCloud) декодеру нельзя включать режим «seekable»: он тогда
    /// требует знать длину файла, читает его до самого конца и (в нашей версии rodio) паникует,
    /// если длины нет. Поэтому MP4 открываем без «seekable», а перемотку делаем пересборкой
    /// декодера (`seek`). Для остальных форматов (MP3, AAC-ADTS) «seekable» безопасен.
    pub fn play_stream(&self, part: &Path, dest: &Path, progress: &DownloadProgress) -> Result<Option<Duration>, AudioError> {
        if progress.is_finished() && dest.exists() {
            return self.play_file(dest);
        }
        let deck = self.active_deck();
        let total = self.install_stream(deck, part, dest, progress)?;
        self.discard_preloaded();
        self.visualizer.clear();
        deck.player.play();
        Ok(total)
    }

    // ----- предзагрузка следующего трека во вторую деку -----

    /// Готовит файл во второй деке: он стоит на паузе, не звучит и не двигается
    /// (на паузе источник не читается), а играющий трек не затрагивается.
    /// Старая предзагрузка заменяется. Громкость второй деки сначала равна громкости
    /// активной; `set_preload_volume` меняет её до переключения.
    pub fn preload_file(&self, path: &Path) -> Result<Option<Duration>, AudioError> {
        self.ensure_not_crossfading()?;
        let idle = self.idle_deck();
        let total = self.install_file(idle, path)?;
        idle.player.set_volume(self.active_deck().player.volume());
        Ok(total)
    }

    /// Есть ли подготовленный трек во второй деке?
    pub fn has_preloaded(&self) -> bool {
        // Во время кроссфейда вторая дека занята уходящим треком, а не предзагрузкой
        !self.is_crossfading() && !self.idle_deck().player.empty()
    }

    /// Громкость ползунка для предзагруженного трека (после переключения он должен звучать так же).
    pub fn set_preload_volume(&self, volume: f32) {
        self.idle_deck().player.set_volume(volume);
    }

    /// Усиление нормализации предзагруженного трека (см. `set_gain`).
    pub fn set_preload_gain(&self, gain: f32) {
        self.idle_deck().gain().set(gain);
    }

    /// Выбросить предзагруженный трек.
    pub fn discard_preloaded(&self) {
        // Если шёл кроссфейд, то уходящий трек обрывается, а приходящий (активная дека) звучит как есть
        let was_fading = self.fade_slot().take().is_some();
        let idle = self.idle_deck();
        if !idle.player.empty() || idle.ctx().is_some() {
            idle.clear();
        }
        if was_fading {
            self.active_deck().player.set_volume(self.slider());
        }
    }

    /// Переключиться на предзагруженный трек: текущий убирается, подготовленный становится
    /// активным. Пауза сохраняется (стояли на паузе, останемся на паузе, играли, играем).
    /// Без предзагрузки ничего не делает и возвращает `false`.
    pub fn switch_to_preloaded(&self) -> bool {
        if !self.has_preloaded() {
            // (во время кроссфейда предзагрузки нет)
            return false;
        }
        let old = self.active_index();
        let was_paused = self.decks[old].player.is_paused();
        self.decks[old].clear(); // старый трек замолкает
        self.active.store(1 - old, Ordering::Release);
        self.visualizer.clear();
        if !was_paused {
            self.decks[1 - old].player.play();
        }
        true
    }

    // ----- кроссфейд: две деки играют вместе -----

    /// Начать кроссфейд на предзагруженный трек: вторая дека начинает играть (с нуля громкости),
    /// и СРАЗУ становится активной, то есть позиция, перемотка, пауза и усиление относятся уже к
    /// новому треку, а прежний (теперь «простаивающий») доигрывает и затихает. Ход фейда двигает
    /// `advance_crossfade`. `false`, если нечего запускать, фейд уже идёт или играющий трек на
    /// паузе (с паузы кроссфейд не начинают).
    pub fn start_crossfade(&self, length: Duration) -> bool {
        if self.is_crossfading() || !self.has_preloaded() || self.is_paused() {
            return false;
        }
        let old = self.active_index();
        let fade = Fade::new(length);
        *self.fade_slot() = Some(fade);
        self.active.store(1 - old, Ordering::Release);
        self.apply_fade_volumes(&fade); // приходящий начинает с нуля, ещё до `play`
        self.decks[1 - old].player.play();
        true
    }

    /// Идёт ли кроссфейд?
    pub fn is_crossfading(&self) -> bool {
        self.fade_slot().is_some()
    }

    /// Подвинуть кроссфейд на `dt` и выставить громкости. Возвращает `true`, когда фейд закончился
    /// именно сейчас (уходящая дека очищена, громкость нового трека равна ползунку).
    pub fn advance_crossfade(&self, dt: Duration) -> bool {
        let fade = {
            let mut slot = self.fade_slot();
            let Some(fade) = slot.as_mut() else { return false };
            fade.advance(dt);
            *fade
        };
        // Если длительность из метаданных оказалась неточной, уходящий источник может
        // закончиться раньше таймера. Не держим новый трек приглушённым в тишине.
        if fade.is_done() || self.idle_deck().player.empty() {
            self.end_crossfade();
            return true;
        }
        self.apply_fade_volumes(&fade);
        false
    }

    /// Закончить кроссфейд сейчас же: уходящий трек обрывается, приходящий звучит в полную громкость.
    /// Без кроссфейда ничего не делает.
    pub fn end_crossfade(&self) {
        if self.fade_slot().take().is_some() {
            self.idle_deck().clear();
            self.active_deck().player.set_volume(self.slider());
        }
    }

    fn fade_slot(&self) -> MutexGuard<'_, Option<Fade>> {
        self.fade.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn slider(&self) -> f32 {
        f32::from_bits(self.slider.load(Ordering::Relaxed))
    }

    fn ensure_not_crossfading(&self) -> Result<(), AudioError> {
        if self.is_crossfading() {
            return Err(AudioError::Engine("идёт кроссфейд: вторая дека занята уходящим треком".to_string()));
        }
        Ok(())
    }

    /// Громкость каждой деки: ползунок × кривая фейда (усиление нормализации уже в источниках).
    fn apply_fade_volumes(&self, fade: &Fade) {
        let (out, incoming) = fade.gains();
        let slider = self.slider();
        self.idle_deck().player.set_volume(slider * out); // уходящий
        self.active_deck().player.set_volume(slider * incoming); // приходящий
    }

    // ----- бесшовный стык: следующий трек в очереди играющей деки -----

    /// Дописывает файл в очередь играющей деки: когда текущий трек кончится, этот начнётся в тот же
    /// сэмпл (без тишины и без участия движка). Возвращает длину, если декодер её знает.
    /// Ошибка, если ничего не играет (дописывать не к чему: трек начался бы сразу).
    /// Усиление нового трека сначала 1.0, меняется через `set_queued_gain`; отменить его можно
    /// до начала через `cancel_queued`; о стыке сообщит `take_transition`.
    pub fn queue_next_file(&self, path: &Path) -> Result<Option<Duration>, AudioError> {
        let deck = self.active_deck();
        if deck.player.empty() {
            return Err(AudioError::Engine("дописывать некуда: сейчас ничего не играет".to_string()));
        }
        let decoder = Decoder::try_from(File::open(path)?)?;
        let total = decoder.total_duration();
        let (gain, cancel) = (TrackGain::new(1.0), Arc::new(AtomicBool::new(false)));
        let source =
            CancelSource::new(GainSource::new(AnalyzedSource::new(decoder, self.visualizer.clone()), gain.clone()), Arc::clone(&cancel));
        deck.reconcile(); // сначала учесть, что очередь могла уже сдвинуться
        deck.stitch().push(gain, cancel);
        deck.player.append(source);
        Ok(total)
    }

    /// Есть ли дописанный трек, который ещё сыграет?
    pub fn has_queued(&self) -> bool {
        let deck = self.active_deck();
        deck.reconcile();
        deck.stitch().has_alive()
    }

    /// Усиление нормализации дописанного трека (он начнёт играть сразу с ним).
    pub fn set_queued_gain(&self, gain: f32) {
        self.active_deck().stitch().set_alive_gain(gain);
    }

    /// Отменяет дописанный трек, пока он не начался: очередь пройдёт его без звука. Играющий
    /// трек не трогает (если стык уже случился, отменять нечего).
    pub fn cancel_queued(&self) {
        let deck = self.active_deck();
        deck.reconcile(); // стык мог уже случиться: играющий трек отменять нельзя
        deck.stitch().cancel_all();
    }

    /// Случился ли стык на дописанный трек с прошлого вопроса? После `true` играет уже новый
    /// трек: позиция начинается с нуля, а усиление деки стало усилением нового трека.
    pub fn take_transition(&self) -> bool {
        let deck = self.active_deck();
        deck.reconcile();
        deck.stitch().take_transition()
    }

    /// Пауза: во время кроссфейда замолкают обе деки (фейд при этом замирает, движок не зовёт `advance_crossfade`).
    pub fn pause(&self) {
        self.active_deck().player.pause();
        if self.is_crossfading() {
            self.idle_deck().player.pause();
        }
    }
    pub fn resume(&self) {
        self.active_deck().player.play();
        if self.is_crossfading() {
            self.idle_deck().player.play();
        }
    }
    pub fn stop(&self) {
        // Стоп убирает всё: и играющий трек, и предзагруженный
        *self.fade_slot() = None;
        for deck in &self.decks {
            deck.clear();
            deck.player.set_volume(self.slider());
        }
        self.visualizer.clear();
    }
    pub fn is_paused(&self) -> bool {
        self.active_deck().player.is_paused()
    }

    /// Трек доиграл (или ничего не загружено)?
    pub fn is_finished(&self) -> bool {
        self.active_deck().player.empty()
    }

    /// Громкость ползунка пользователя: 1.0 = как в файле, 0.5 = вдвое тише.
    pub fn set_volume(&self, volume: f32) {
        // Визуализатор от громкости не зависит: он анализирует звук ДО ползунка громкости.
        self.slider.store(volume.to_bits(), Ordering::Relaxed);
        let fade = *self.fade_slot();
        match fade {
            Some(fade) => self.apply_fade_volumes(&fade),
            None => self.active_deck().player.set_volume(volume),
        }
    }

    /// Усиление нормализации играющего трека (1.0 = без изменений). Отдельно от ползунка:
    /// итоговая громкость = ползунок × усиление. Действует с ближайшего сэмпла.
    pub fn set_gain(&self, gain: f32) {
        self.active_deck().gain().set(gain);
    }

    /// Усиление, которое сейчас применено к играющему треку.
    pub fn gain(&self) -> f32 {
        self.active_deck().gain().get()
    }

    /// Текущая позиция воспроизведения.
    pub fn position(&self) -> Duration {
        let deck = self.active_deck();
        let offset = deck.ctx().as_ref().map_or(Duration::ZERO, |c| c.offset);
        deck.player.get_pos() + offset
    }

    /// Перемотка на указанную позицию.
    ///
    /// Для докачиваемого MP4 это пересборка: новый декодер поверх того же файла с начала,
    /// перемотка вперёд до нужного места (по уже скачанным данным это быстро), и он заменяет
    /// старый. Прямая перемотка назад там ненадёжна: декодер помнит лишь последние ~64 КБ,
    /// а на более далёкую перемотку отвечает «успехом», после которого звук просто кончается.
    /// Вызов синхронный: для растущего файла движок готовит декодер в фоне.
    pub fn seek(&self, pos: Duration) -> Result<(), AudioError> {
        let deck = self.active_deck();
        let stream = deck.ctx().clone();
        if let Some(ctx) = stream {
            let seek = ctx.prepare_seek(pos, Arc::default())?;
            self.install_seek(seek, deck.player.is_paused());
        } else {
            deck.player.try_seek(pos)?;
        }
        Ok(())
    }

    /// Очистка деки сбрасывает позицию rodio, но не усиление трека. Смещение хранится в ctx.
    fn install_seek(&self, seek: PreparedSeek, paused: bool) {
        let deck = self.active_deck();
        deck.clear();
        self.visualizer.clear();
        *deck.ctx() = Some(seek.ctx);
        deck.append(seek.source, &self.visualizer);
        if !paused {
            deck.player.play();
        }
    }
}

/// Сколько ждём первые байты докачиваемого файла.
const STREAM_START_TIMEOUT: Duration = Duration::from_secs(15);

/// Строит декодер поверх докачиваемого файла. `mp4 = true` отключает режим «seekable» (почему,
/// см. `AudioPlayer::play_stream`).
fn build_stream_decoder(reader: GrowingFile, mp4: bool, hint: Option<&str>) -> Result<Decoder<GrowingFile>, AudioError> {
    let mut builder = Decoder::builder().with_data(reader).with_seekable(!mp4);
    if let Some(hint) = hint {
        builder = builder.with_hint(hint); // подсказка формата; на неверную декодер не обидится
    }
    Ok(builder.build()?)
}

#[cfg(test)]
mod stream_tests {
    //! Тесты игры «по мере скачивания». Докачку имитирует поток, который дописывает файл кусками.
    //! Первые три теста работают без звукового устройства, последний при его отсутствии пропускается.

    use super::*;
    use std::fs;
    use std::io::Write;
    use std::thread;

    /// Маленький фрагментированный MP4 (4 с синуса, 8 кГц, AAC): как кусочек SoundCloud.
    const FMP4: &[u8] = include_bytes!("../tests/data/fmp4_4s.m4a");

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mcrate-stream-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Дописывает `data` в файл кусками по `chunk` байт с паузами, как загрузчик.
    fn spawn_writer(path: PathBuf, data: Vec<u8>, progress: DownloadProgress, chunk: usize, pause_ms: u64) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            let mut file = File::create(&path).unwrap();
            for part in data.chunks(chunk) {
                file.write_all(part).unwrap();
                progress.add_bytes(part.len() as u64);
                thread::sleep(Duration::from_millis(pause_ms));
            }
            progress.finish();
        })
    }

    /// WAV: 8 кГц, моно, 16 бит, синус.
    fn sine_wav(seconds: u32) -> Vec<u8> {
        let samples = 8000 * seconds;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + samples * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(samples * 2).to_le_bytes());
        for i in 0..samples {
            let v = ((i as f32 * 440.0 * std::f32::consts::TAU / 8000.0).sin() * 8000.0) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes
    }

    /// Открывает полностью готовый файл (загрузка «уже закончилась»).
    fn finished_reader(dir: &TempDir, name: &str, data: &[u8]) -> GrowingFile {
        let path = dir.0.join(name);
        fs::write(&path, data).unwrap();
        let progress = DownloadProgress::new();
        progress.add_bytes(data.len() as u64);
        progress.finish();
        GrowingFile::open(&path, &path, progress).unwrap()
    }

    #[test]
    fn wav_decodes_completely_while_growing() {
        let dir = TempDir::new("wav");
        let part = dir.0.join("a.wav.part");
        let data = sine_wav(3);
        fs::write(&part, &data[..2000]).unwrap(); // первый кусок уже есть
        let progress = DownloadProgress::new();
        progress.add_bytes(2000);
        let reader = GrowingFile::open(&part, &part, progress.clone()).unwrap();
        // остальное «докачивается» уже после того, как декодер начал читать
        let rest = data[2000..].to_vec();
        let (p2, part2) = (progress.clone(), part.clone());
        let writer = thread::spawn(move || {
            let mut f = fs::OpenOptions::new().append(true).open(&part2).unwrap();
            for chunk in rest.chunks(3000) {
                thread::sleep(Duration::from_millis(3));
                f.write_all(chunk).unwrap();
                p2.add_bytes(chunk.len() as u64);
            }
            p2.finish();
        });
        let decoder = build_stream_decoder(reader, false, Some("wav")).unwrap();
        assert_eq!(decoder.count(), 3 * 8000); // все сэмплы на месте, ни одного не потеряно
        writer.join().unwrap();
    }

    /// Длину загрузки не сообщаем: готовность определяется декодированием, а не долей байтов.
    fn partial_wav(dir: &TempDir, data: &[u8]) -> StreamCtx {
        let part = dir.0.join("stream.wav.part");
        fs::write(&part, data).unwrap();
        let progress = DownloadProgress::new();
        progress.add_bytes(data.len() as u64);
        StreamCtx {
            part,
            dest: dir.0.join("stream.wav"),
            progress,
            hint: Some("wav".to_owned()),
            mp4: false,
            cancel: Arc::default(),
            offset: Duration::ZERO,
        }
    }

    #[test]
    fn seek_waits_for_target_samples_not_download_completion() {
        let dir = TempDir::new("seek-grow");
        let data = sine_wav(30);
        let stream = partial_wav(&dir, &data[..160_000]);
        let target = Duration::from_secs(15);
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = stream.clone();
        thread::spawn(move || tx.send(ctx.prepare_seek(target, Arc::default())).unwrap());
        assert!(matches!(rx.recv_timeout(Duration::from_millis(150)), Err(std::sync::mpsc::RecvTimeoutError::Timeout)));

        let mut file = fs::OpenOptions::new().append(true).open(&stream.part).unwrap();
        file.write_all(&data[160_000..320_000]).unwrap();
        stream.progress.add_bytes(160_000);
        let prepared = rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap();
        assert_eq!(prepared.ctx.offset, target);
        assert!(!stream.progress.is_finished());
        file.write_all(&data[320_000..]).unwrap();
        stream.progress.add_bytes((data.len() - 320_000) as u64);
        stream.progress.finish();
        assert_eq!(prepared.source.count(), 15 * 8000, "смещение должно совпадать с реальными сэмплами");
    }

    #[test]
    fn cancelling_seek_leaves_other_readers_and_download_alive() {
        let dir = TempDir::new("seek-cancel");
        let stream = partial_wav(&dir, &sine_wav(30)[..160_000]);
        let cancel = Arc::new(AtomicBool::new(false));
        let (ctx, flag) = (stream.clone(), cancel.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || tx.send(ctx.prepare_seek(Duration::from_secs(20), flag).is_err()).unwrap());
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        cancel.store(true, Ordering::Relaxed);
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
        assert!(!stream.progress.is_cancelled());
        assert!(!stream.cancel.load(Ordering::Relaxed));
        let prepared = stream.prepare_seek(Duration::from_secs(1), Arc::default()).unwrap();
        assert!(!prepared.source.is_exhausted());
    }

    #[test]
    fn fmp4_plays_while_growing_like_after_full_download() {
        let dir = TempDir::new("fmp4");
        // эталон: сколько сэмплов выходит из полностью готового файла
        let reference = {
            let reader = finished_reader(&dir, "ref.m4a", FMP4);
            assert!(reader.looks_like_mp4());
            build_stream_decoder(reader, true, Some("m4a")).unwrap().count()
        };
        assert!(reference >= 4 * 8000, "эталон слишком короткий: {reference}");

        // тот же файл, но он растёт маленькими кусками уже во время декодирования
        let part = dir.0.join("g.m4a.part");
        File::create(&part).unwrap();
        let progress = DownloadProgress::new();
        let writer = spawn_writer(part.clone(), FMP4.to_vec(), progress.clone(), 700, 2);
        // как в движке: ждём запас, и только потом открываем
        assert!(matches!(progress.wait_for_bytes(HEADER_LEN as u64, Duration::from_secs(5)), Available::Data(_)));
        let reader = GrowingFile::open(&part, &part, progress).unwrap();
        assert!(reader.looks_like_mp4());
        let decoder = build_stream_decoder(reader, true, Some("m4a")).unwrap();
        assert_eq!(decoder.count(), reference);
        writer.join().unwrap();
    }

    #[test]
    fn fmp4_rebuild_seek_works_in_any_direction() {
        let dir = TempDir::new("rebuild");
        let path = dir.0.join("s.m4a");
        fs::write(&path, FMP4).unwrap();
        let total = {
            let reader = finished_reader(&dir, "t.m4a", FMP4);
            build_stream_decoder(reader, true, Some("m4a")).unwrap().count() as f64
        };
        // как делает `AudioPlayer::seek`: каждый раз НОВЫЙ декодер, перемотка вперёд от начала
        for secs in [2.0, 0.5, 3.0, 1.0, 0.0] {
            let reader = finished_reader(&dir, "r.m4a", FMP4);
            let mut decoder = build_stream_decoder(reader, true, Some("m4a")).unwrap();
            decoder.try_seek(Duration::from_secs_f64(secs)).unwrap();
            let left = decoder.count() as f64;
            let expected = total - secs * 8000.0;
            // допуск: кадры AAC по 1024 сэмпла, перемотка попадает на границу кадра
            assert!((left - expected).abs() <= 2100.0, "после перемотки на {secs} с осталось {left}, ждали около {expected}");
        }
    }

    // ----- две деки: предзагрузка и переключение -----

    fn device() -> Option<AudioPlayer> {
        match AudioPlayer::new() {
            Ok(player) => Some(player),
            Err(_) => {
                eprintln!("тест пропущен: нет звукового устройства");
                None
            }
        }
    }

    fn wav_file(dir: &TempDir, name: &str, seconds: u32) -> PathBuf {
        let path = dir.0.join(name);
        fs::write(&path, sine_wav(seconds)).unwrap();
        path
    }

    #[test]
    fn preload_leaves_active_track_alone_and_does_not_advance() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("preload");
        let (a, b) = (wav_file(&dir, "a.wav", 30), wav_file(&dir, "b.wav", 5));
        player.play_file(&a).unwrap();
        player.pause();
        assert!(!player.has_preloaded());

        let total = player.preload_file(&b).unwrap().expect("длина WAV известна");
        assert!(total >= Duration::from_millis(4900) && total <= Duration::from_millis(5100), "{total:?}");
        assert!(player.has_preloaded());
        assert!(player.is_paused(), "активный трек должен остаться на паузе");
        assert!(!player.is_finished(), "активный трек не тронут");

        // Предзагруженная дека на паузе не читает источник: за это время она не уходит вперёд.
        thread::sleep(Duration::from_millis(300));
        assert!(player.idle_deck().player.is_paused());
        assert_eq!(player.idle_deck().player.get_pos(), Duration::ZERO);
        assert!(!player.idle_deck().player.empty());
    }

    #[test]
    fn preload_volume_can_be_updated_before_switch() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("preload-volume");
        player.play_file(&wav_file(&dir, "a.wav", 30)).unwrap();
        player.set_volume(0.8);
        player.preload_file(&wav_file(&dir, "b.wav", 30)).unwrap();

        player.set_preload_volume(0.35);
        assert!(near(player.idle_deck().player.volume(), 0.35));
        assert!(player.switch_to_preloaded());
        assert!(near(player.active_deck().player.volume(), 0.35));
    }

    #[test]
    fn switch_makes_preloaded_active_and_keeps_pause() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("switch");
        let (a, b) = (wav_file(&dir, "a.wav", 30), wav_file(&dir, "b.wav", 5));
        player.play_file(&a).unwrap();
        player.pause();
        player.preload_file(&b).unwrap();
        let old = player.active_index();

        assert!(player.switch_to_preloaded());
        assert_eq!(player.active_index(), 1 - old);
        assert!(!player.has_preloaded(), "после переключения предзагрузки нет");
        assert!(player.decks[old].player.empty(), "старый трек убран");
        assert!(player.is_paused(), "пауза сохраняется");
        assert!(!player.is_finished(), "новый трек загружен в активную деку");
        assert_eq!(player.position(), Duration::ZERO);
    }

    #[test]
    fn switch_keeps_playing_state() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("switch-play");
        let (a, b) = (wav_file(&dir, "a.wav", 30), wav_file(&dir, "b.wav", 30));
        player.play_file(&a).unwrap();
        player.preload_file(&b).unwrap();
        assert!(player.switch_to_preloaded());
        assert!(!player.is_paused(), "играли, значит играем");
    }

    #[test]
    fn switch_without_preload_does_nothing() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("switch-none");
        player.play_file(&wav_file(&dir, "a.wav", 30)).unwrap();
        player.pause();
        let old = player.active_index();
        assert!(!player.switch_to_preloaded());
        assert_eq!(player.active_index(), old);
        assert!(!player.is_finished());
    }

    // ----- кроссфейд -----

    /// Два длинных трека (300 с: нулевое устройство в тестах проглатывает звук быстрее реального
    /// времени), первый играет, второй предзагружен.
    fn playing_with_preload(name: &str) -> Option<(AudioPlayer, TempDir)> {
        let player = device()?;
        let dir = TempDir::new(name);
        let (a, b) = (wav_file(&dir, "a.wav", 300), wav_file(&dir, "b.wav", 300));
        player.play_file(&a).unwrap();
        player.preload_file(&b).unwrap();
        Some((player, dir))
    }

    fn vol(player: &AudioPlayer, deck: usize) -> f32 {
        player.decks[deck].player.volume()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn crossfade_finishes_when_outgoing_source_ends_early() {
        let Some((player, _dir)) = playing_with_preload("cf-early-end") else { return };
        player.set_volume(0.6);
        assert!(player.start_crossfade(Duration::from_secs(5)));
        let incoming = player.active_index();
        player.decks[1 - incoming].clear(); // имитируем конец уходящего источника раньше таймера

        assert!(player.advance_crossfade(Duration::ZERO));
        assert!(!player.is_crossfading());
        assert!(near(vol(&player, incoming), 0.6), "новый трек должен вернуться к громкости ползунка");
    }

    #[test]
    fn crossfade_needs_a_preloaded_track_and_a_playing_one() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("cf-needs");
        player.play_file(&wav_file(&dir, "a.wav", 300)).unwrap();
        assert!(!player.start_crossfade(Duration::from_secs(1)), "без предзагрузки фейдить нечего");
        player.preload_file(&wav_file(&dir, "b.wav", 300)).unwrap();
        player.pause();
        assert!(!player.start_crossfade(Duration::from_secs(1)), "с паузы кроссфейд не начинают");
        assert!(!player.is_crossfading());
        assert!(player.has_preloaded(), "отказ ничего не сломал");
    }

    #[test]
    fn crossfade_swaps_active_deck_and_follows_the_equal_power_curve() {
        let Some((player, _dir)) = playing_with_preload("cf-curve") else { return };
        let old = player.active_index();
        player.set_volume(0.8);
        assert!(player.start_crossfade(Duration::from_secs(2)));
        assert!(player.is_crossfading());
        assert_eq!(player.active_index(), 1 - old, "новый трек сразу становится активным");
        assert!(!player.has_preloaded(), "вторая дека занята уходящим треком");
        assert!(!player.is_paused());
        assert!(near(vol(&player, old), 0.8) && near(vol(&player, 1 - old), 0.0));

        assert!(!player.advance_crossfade(Duration::from_secs(1))); // середина
        let half = std::f32::consts::FRAC_1_SQRT_2 * 0.8;
        assert!(near(vol(&player, old), half) && near(vol(&player, 1 - old), half), "{} {}", vol(&player, old), vol(&player, 1 - old));

        assert!(player.advance_crossfade(Duration::from_secs(5)), "конец фейда сообщается один раз");
        assert!(!player.advance_crossfade(Duration::from_secs(1)));
        assert!(!player.is_crossfading());
        assert!(player.decks[old].player.empty(), "уходящий трек убран");
        assert!(!player.is_finished(), "новый трек играет");
        assert!(near(vol(&player, 1 - old), 0.8), "после фейда громкость равна ползунку");
    }

    #[test]
    fn slider_during_crossfade_scales_both_decks() {
        let Some((player, _dir)) = playing_with_preload("cf-slider") else { return };
        let old = player.active_index();
        assert!(player.start_crossfade(Duration::from_secs(2)));
        player.advance_crossfade(Duration::from_secs(1));
        player.set_volume(0.5);
        let half = std::f32::consts::FRAC_1_SQRT_2 * 0.5;
        assert!(near(vol(&player, old), half) && near(vol(&player, 1 - old), half));
    }

    #[test]
    fn pause_and_resume_cover_both_decks_during_crossfade() {
        let Some((player, _dir)) = playing_with_preload("cf-pause") else { return };
        let old = player.active_index();
        assert!(player.start_crossfade(Duration::from_secs(2)));
        player.pause();
        assert!(player.decks[old].player.is_paused() && player.decks[1 - old].player.is_paused());
        player.resume();
        assert!(!player.decks[old].player.is_paused() && !player.decks[1 - old].player.is_paused());
    }

    #[test]
    fn ending_a_crossfade_early_keeps_only_the_new_track() {
        let Some((player, _dir)) = playing_with_preload("cf-end") else { return };
        let old = player.active_index();
        assert!(player.start_crossfade(Duration::from_secs(5)));
        player.end_crossfade();
        assert!(!player.is_crossfading());
        assert!(player.decks[old].player.empty());
        assert!(near(vol(&player, 1 - old), 1.0));
        player.end_crossfade(); // повторный вызов безвреден
    }

    #[test]
    fn explicit_play_or_stop_cancels_a_crossfade() {
        let Some((player, dir)) = playing_with_preload("cf-cancel") else { return };
        let old = player.active_index();
        assert!(player.start_crossfade(Duration::from_secs(5)));
        player.play_file(&wav_file(&dir, "c.wav", 300)).unwrap(); // «играть ЭТО»: фейд устарел
        assert!(!player.is_crossfading());
        assert!(player.decks[old].player.empty(), "уходящий трек убран");
        assert!(near(vol(&player, 1 - old), 1.0), "новый трек звучит в полную громкость");

        player.preload_file(&wav_file(&dir, "d.wav", 300)).unwrap();
        assert!(player.start_crossfade(Duration::from_secs(5)));
        player.set_volume(0.7);
        player.stop();
        assert!(!player.is_crossfading() && player.is_finished());
        assert!(player.decks.iter().all(|d| d.player.empty() && near(d.player.volume(), 0.7)));
    }

    #[test]
    fn preload_is_refused_while_the_second_deck_is_fading_out() {
        let Some((player, dir)) = playing_with_preload("cf-busy") else { return };
        assert!(player.start_crossfade(Duration::from_secs(5)));
        assert!(player.preload_file(&wav_file(&dir, "c.wav", 300)).is_err());
        assert!(player.is_crossfading(), "отказ не мешает идущему фейду");
    }

    #[test]
    fn play_file_and_stop_discard_preloaded() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("discard");
        let (a, b, c) = (wav_file(&dir, "a.wav", 30), wav_file(&dir, "b.wav", 30), wav_file(&dir, "c.wav", 30));
        player.play_file(&a).unwrap();
        player.preload_file(&b).unwrap();
        player.play_file(&c).unwrap(); // явный запуск другого трека: предзагрузка устарела
        assert!(!player.has_preloaded());

        player.preload_file(&b).unwrap();
        player.stop();
        assert!(!player.has_preloaded());
        assert!(player.is_finished());
    }

    #[test]
    fn failed_preload_changes_nothing() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("bad");
        let (a, b) = (wav_file(&dir, "a.wav", 30), wav_file(&dir, "b.wav", 30));
        player.play_file(&a).unwrap();
        player.pause();
        player.preload_file(&b).unwrap();
        assert!(player.preload_file(&dir.0.join("нет-такого.wav")).is_err());
        assert!(player.has_preloaded(), "прежняя предзагрузка осталась");
        assert!(!player.is_finished(), "активный трек не тронут");
    }

    #[test]
    fn audio_player_streams_and_seeks_fmp4() {
        let Ok(player) = AudioPlayer::new() else {
            eprintln!("тест пропущен: нет звукового устройства");
            return;
        };
        let dir = TempDir::new("player");
        let part = dir.0.join("p.m4a.part");
        let dest = dir.0.join("p.m4a");
        File::create(&part).unwrap();
        let progress = DownloadProgress::new();
        let writer = spawn_writer(part.clone(), FMP4.to_vec(), progress.clone(), 2000, 1);
        // дождёмся запаса, как движок
        assert!(matches!(progress.wait_for_bytes(4000, Duration::from_secs(5)), Available::Data(_)));
        player.play_stream(&part, &dest, &progress).unwrap();
        assert!(!player.is_paused());

        // перемотка вперёд и назад пересборкой; позиция считается с учётом смещения
        player.seek(Duration::from_secs(2)).unwrap();
        let pos = player.position();
        assert!(pos >= Duration::from_secs(2) && pos < Duration::from_secs(3), "позиция после перемотки: {pos:?}");
        player.seek(Duration::from_secs(1)).unwrap();
        let pos = player.position();
        assert!(pos >= Duration::from_secs(1) && pos < Duration::from_secs(2), "позиция после перемотки назад: {pos:?}");

        // пауза сохраняется при перемотке
        player.pause();
        player.seek(Duration::from_secs(2)).unwrap();
        assert!(player.is_paused());
        writer.join().unwrap();
        player.stop();
    }

    // ----- бесшовный стык: следующий трек в очереди играющей деки -----

    /// Ждёт стык (до 5 с, опрос каждую миллисекунду). На виртуальном устройстве звук уходит быстрее
    /// реального времени, поэтому короткий первый трек кончается почти сразу после снятия паузы.
    fn wait_transition(player: &AudioPlayer) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if player.take_transition() {
                return true;
            }
            thread::sleep(Duration::from_millis(1));
        }
        false
    }

    #[test]
    fn queued_track_takes_over_gain_and_position_at_the_boundary() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-basic");
        // Второй трек длинный, чтобы он не успел кончиться, пока тест проверяет состояние
        let (a, b) = (wav_file(&dir, "a.wav", 1), wav_file(&dir, "b.wav", 300));
        player.play_file(&a).unwrap();
        player.pause(); // первый стоит, пока не проверим подготовку
        player.queue_next_file(&b).unwrap();
        player.set_queued_gain(0.3);
        assert!(player.has_queued());
        assert_eq!(player.gain(), 1.0, "пока играет первый, усиление деки его собственное");
        assert!(!player.take_transition(), "первый на паузе, стыка нет");

        player.resume();
        assert!(wait_transition(&player), "стык не случился");
        assert_eq!(player.gain(), 0.3, "усиление деки стало усилением нового трека");
        assert!(!player.has_queued());
        assert!(!player.is_finished(), "после стыка играет второй трек");
        assert!(!player.take_transition(), "стык сообщается один раз");
        player.stop();
    }

    #[test]
    fn cancelled_queued_track_is_skipped_and_the_next_one_follows() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-cancel");
        let (a, b, c) = (wav_file(&dir, "a.wav", 1), wav_file(&dir, "b.wav", 300), wav_file(&dir, "c.wav", 300));
        player.play_file(&a).unwrap();
        player.pause();
        player.queue_next_file(&b).unwrap();
        player.set_queued_gain(0.9);
        player.cancel_queued(); // B больше не нужен (режим очереди сменили)
        assert!(!player.has_queued());
        player.queue_next_file(&c).unwrap();
        player.set_queued_gain(0.5);
        assert!(player.has_queued());

        player.resume();
        assert!(wait_transition(&player));
        assert_eq!(player.gain(), 0.5, "заиграл C, а не отменённый B");
        assert!(!player.is_finished());
        player.stop();
    }

    #[test]
    fn queue_next_needs_something_to_continue() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-empty");
        assert!(player.queue_next_file(&wav_file(&dir, "a.wav", 1)).is_err(), "дописывать не к чему");
        assert!(!player.has_queued());
    }

    #[test]
    fn broken_file_is_not_queued() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-broken");
        let junk = dir.0.join("junk.wav");
        fs::write(&junk, b"not audio at all").unwrap();
        player.play_file(&wav_file(&dir, "a.wav", 30)).unwrap();
        player.pause();
        assert!(player.queue_next_file(&junk).is_err());
        assert!(!player.has_queued());
        assert!(!player.is_finished(), "играющий трек не пострадал");
    }

    #[test]
    fn play_file_and_stop_drop_the_queued_track() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-drop");
        let (a, b, c) = (wav_file(&dir, "a.wav", 30), wav_file(&dir, "b.wav", 30), wav_file(&dir, "c.wav", 30));
        player.play_file(&a).unwrap();
        player.queue_next_file(&b).unwrap();
        player.play_file(&c).unwrap(); // явный запуск другого трека: дописанный устарел
        assert!(!player.has_queued());

        player.queue_next_file(&b).unwrap();
        player.stop();
        assert!(!player.has_queued());
        assert!(player.is_finished());
    }

    #[test]
    fn rebuild_seek_of_a_stream_drops_the_queued_track() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-seek");
        let part = dir.0.join("p.m4a.part");
        let dest = dir.0.join("p.m4a");
        File::create(&part).unwrap();
        let progress = DownloadProgress::new();
        let writer = spawn_writer(part.clone(), FMP4.to_vec(), progress.clone(), 2000, 1);
        assert!(matches!(progress.wait_for_bytes(4000, Duration::from_secs(5)), Available::Data(_)));
        player.play_stream(&part, &dest, &progress).unwrap();
        player.pause();
        player.queue_next_file(&wav_file(&dir, "b.wav", 30)).unwrap();
        assert!(player.has_queued());

        // Перемотка MP4 пересобирает очередь деки целиком, дописанный трек в ней не остаётся
        writer.join().unwrap();
        player.seek(Duration::from_secs(2)).unwrap();
        assert!(!player.has_queued(), "после пересборки очереди дописанного трека больше нет");
        assert!(!player.is_finished(), "перемотанный трек на месте");
        player.stop();
    }

    #[test]
    fn transition_forgets_the_seek_offset_of_the_previous_stream() {
        let Some(player) = device() else { return };
        let dir = TempDir::new("stitch-offset");
        let part = dir.0.join("p.m4a.part");
        let dest = dir.0.join("p.m4a");
        File::create(&part).unwrap();
        let progress = DownloadProgress::new();
        let writer = spawn_writer(part.clone(), FMP4.to_vec(), progress.clone(), 2000, 1);
        assert!(matches!(progress.wait_for_bytes(4000, Duration::from_secs(5)), Available::Data(_)));
        player.play_stream(&part, &dest, &progress).unwrap();
        writer.join().unwrap();
        player.seek(Duration::from_secs(1)).unwrap(); // у деки теперь смещение +1 с
        player.pause();
        player.queue_next_file(&wav_file(&dir, "b.wav", 300)).unwrap();

        player.resume();
        assert!(wait_transition(&player), "стык не случился");
        // Смещение перемотки прошлого потока не должно попасть в позицию нового трека (проверяем сами
        // данные, а не позицию: на виртуальном устройстве звук идёт быстрее реального времени)
        assert!(player.active_deck().ctx().is_none(), "данные потока прошлого трека остались в деке");
        player.stop();
    }
}
