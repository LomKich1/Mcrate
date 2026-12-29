# Для готового текста и результатов других моделей используем одну акустическую шкалу CTC.
import gc
import io
import wave
import tempfile
import unicodedata


def progress(phase, count, done=0, total=0):
    # Отдельный канал прогресса: без фрагментов текста и путей к файлам.
    print('MCRATE', phase, count, done, total, file=sys.stderr, flush=True)


def count_qwen(engine):
    from transformers import TextStreamer
    from functools import partial

    class Counter(TextStreamer):
        def on_finalized_text(self, text, stream_end=False):
            self.buffer = getattr(self, 'buffer', '') + text
            content = self.buffer.partition('<asr_text>')[-1] if '<asr_text>' in self.buffer else self.buffer
            if content.strip(): progress('words', len(content.split()))

    counter = Counter(engine.processor.tokenizer, skip_prompt=True, skip_special_tokens=True)
    engine.model.generate = partial(engine.model.generate, streamer=counter)


def transcribe(method, pcm, gpu, torch):
    if method == 'qwen':
        from qwen_asr import Qwen3ASRModel
        engine = Qwen3ASRModel.from_pretrained(str(ROOT / 'Qwen3-ASR-1.7B'),
            device_map='cuda:0' if gpu else 'cpu', dtype=torch.bfloat16 if gpu else torch.float32,
            max_inference_batch_size=1, max_new_tokens=2048, local_files_only=True)
        count_qwen(engine)
        return engine.transcribe(audio=(pcm, RATE))[0].text
    folder = ROOT / 'whisper.cpp'
    cmd = [str(folder / 'Release/whisper-cli.exe'), '-m', str(folder / 'ggml-large-v3-turbo-q5_0.bin'),
           '-l', 'auto', '-t', '2', '-np', '-f', '-']
    if not gpu:
        cmd.append('-ng')
    data = io.BytesIO()
    with wave.open(data, 'wb') as wav:
        wav.setparams((1, 2, RATE, 0, 'NONE', 'NONE'))
        wav.writeframes((pcm * 32768).astype('<i2').tobytes())
    with tempfile.TemporaryDirectory(dir=ROOT) as temp:
        dest = Path(temp) / 'result'
        import re
        count = 0
        with tempfile.TemporaryFile(dir=temp) as stream:
            stream.write(data.getvalue())
            stream.seek(0)
            with subprocess.Popen(cmd + ['-otxt', '-of', str(dest)], stdin=stream,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as proc:
                for line in proc.stdout:
                    match = re.search(rb'--> (\d+):(\d+):(\d+)\.(\d{3})\]\s*(.*)', line)
                    if not match: continue
                    hours, minutes, seconds, ms = map(int, match.groups()[:4])
                    end = ((hours * 60 + minutes) * 60 + seconds) * 1000 + ms
                    count += len(match[5].split())
                    progress('ctc', count, end, len(pcm) * 1000 // RATE)
                if proc.wait(): raise RuntimeError('whisper')
        return dest.with_suffix('.txt').read_text(encoding='utf-8-sig')


def acoustic(model, extractor, pcm, torch, np, count):
    scores = []
    for start in range(0, len(pcm), STEP):
        left = max(0, start - PAD)
        chunk = pcm[left:start + STEP + PAD]
        data = extractor(chunk, sampling_rate=RATE, return_tensors='pt')
        with torch.inference_mode():
            out = model(**{k: v.to(model.device) for k, v in data.items()}).logits[0]
            offset = (start - left) // 320
            scores.append(out[offset:offset + STEP // 320].log_softmax(-1).cpu().numpy())
            progress('audio', count, min(len(pcm), start + STEP), len(pcm))
    return np.concatenate(scores)


def align(scores, rows, vocab, np):
    # Нечётные позиции пути — символы, чётные — паузы. Метки из LRC ограничивают поиск.
    letters, word_spans, anchors = [], [], []
    for stamp, text in rows:
        for word in text.split():
            ids = [vocab[c] for c in unicodedata.normalize('NFKC', word).lower() if c in vocab and c.isalnum()]
            if not ids:
                if word_spans: word_spans[-1][2] += word
                continue
            if letters: letters.append(1)
            if stamp >= 0:
                anchors.append((len(letters) * 2 + 1, stamp // 20))
                stamp = -1
            word_spans.append([len(letters), len(letters) + len(ids), word])
            letters.extend(ids)
    n = 2 * len(letters) + 1
    if not letters or n * len(scores) > 160_000_000 or len(letters) > len(scores):
        raise ValueError('alignment size')
    states = np.zeros(n, dtype=np.int32)
    states[1::2] = letters
    skip = np.full(n, -np.inf, dtype=np.float32)
    skip[2:] = np.where(states[2:] != states[:-2], 0, -np.inf)
    back = np.empty((len(scores), n), dtype=np.uint8)
    prev = np.full(n + 2, -np.inf, dtype=np.float32)
    prev[2] = 0
    idx, times = np.array(anchors, dtype=np.int32).reshape(-1, 2).T
    for t, frame in enumerate(scores):
        if t % 100 == 0: progress('align', len(word_spans), t, len(scores))
        stay, step, jump = prev[2:], prev[1:-1], prev[:-2] + skip
        best = np.maximum(stay, step)
        back[t] = np.where(jump > best, 2, step > stay)
        prev[2:] = np.maximum(best, jump) + frame[states]
        # Мягкая привязка: небольшая неточность времени строки не сдвигает весь текст.
        if len(idx): prev[idx + 2] -= np.maximum(0, abs(t - times) - 15) * 0.35
    if not np.isfinite(prev[-2:]).any(): raise ValueError('alignment failed')
    j = n - 1 if prev[-1] > prev[-2] else n - 2
    path = np.empty(len(scores), dtype=np.int32)
    for t in reversed(range(len(scores))):
        path[t] = j
        j -= int(back[t, j])
    return [[int(path.searchsorted(2*a+1))*20, int(path.searchsorted(2*b))*20, word] for a, b, word in word_spans]
