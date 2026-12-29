"""Локальный экспериментальный движок Mcrate: только веса safetensors и локальный файл."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(os.environ['LOCALAPPDATA']) / 'Mcrate' / 'LyricsLab'
MODEL = ROOT / 'w2v-bert-2.0-music-lyrics-ctc'
RATE = 16000
STEP = 20 * RATE
PAD = 3 * RATE
os.environ.update(HF_HUB_OFFLINE='1', OMP_NUM_THREADS='2', MKL_NUM_THREADS='2')


def save(path, result):
    temp = path.with_suffix('.tmp')
    temp.write_text(json.dumps(result), encoding='utf-8')
    temp.replace(path)


def decode(model, extractor, vocab, pcm, start, torch):
    left = max(0, start - PAD)
    end = min(len(pcm), start + STEP)
    data = extractor(pcm[left:end + PAD], sampling_rate=RATE, return_tensors='pt')
    with torch.inference_mode():
        inputs = {k: v.to(model.device) for k, v in data.items()}
        ids = model(**inputs).logits[0].argmax(-1).tolist()
    result = []
    word = ''
    last = 0
    for index, token in enumerate(ids + [1]):
        char = vocab.get(token, '')
        if char == '|' and word:
            if start <= (begin + finish) // 2 < end:
                result.append([begin // 16, finish // 16, word])
            word = ''
        elif token > 2:
            if not word:
                begin = left + index * 320
            finish = left + (index + 1) * 320
            if token != last:
                word += char
        last = token
    return result


def run(path):
    with path.open('rb') as f:
        key = hashlib.file_digest(f, 'sha256').hexdigest()
    method = sys.argv[4] if len(sys.argv) > 4 else 'ctc'
    reference = sys.stdin.buffer.read() if method == 'align' else b''
    if method != 'ctc':
        key = hashlib.sha256(key.encode() + method.encode() + reference).hexdigest()
    folder = ROOT / 'transcripts' / 'ctc-v1'
    folder.mkdir(parents=True, exist_ok=True)
    cache = folder / (key + '.json')
    state = json.loads(cache.read_bytes()) if cache.exists() else {'offset': 0, 'words': []}
    if not state.get('complete'):
        if sys.argv[2] == 'cached':
            return
        from transformers import Wav2Vec2BertForCTC, SeamlessM4TFeatureExtractor
        import torch
        import numpy as np
        torch.set_num_threads(2)
        vocab = {v: k for k, v in json.loads((MODEL / 'vocab.json').read_bytes()).items()}
        assert vocab[1] == '|'
        ffmpeg = ROOT.parents[1] / 'Microsoft' / 'WinGet' / 'Links' / 'ffmpeg.exe'
        raw = subprocess.check_output([str(ffmpeg), '-nostdin', '-v', 'error', '-protocol_whitelist', 'file',
            '-i', str(path), '-map', '0:a:0', '-t', '1201', '-ac', '1', '-ar', str(RATE), '-f', 's16le', '-'])
        pcm = np.frombuffer(raw, dtype='<i2').astype(np.float32) / 32768
        if not 0 < len(pcm) <= RATE * 1200:
            raise ValueError('duration')
        gpu = sys.argv[3] == 'cuda' and torch.cuda.is_available() and torch.cuda.mem_get_info()[0] >= 5 * 1024**3
        rows = json.loads(reference) if reference else []
        if method in ('qwen', 'whisper'):
            if method == 'qwen' and gpu and torch.cuda.mem_get_info()[0] < 8 * 1024**3:
                raise RuntimeError('VRAM')
            if not state.get('recognized'):
                state['recognized'] = transcribe(method, pcm, gpu, torch)
                save(cache, state)
            rows = [(-1, state['recognized'])]
            gc.collect()
            if gpu: torch.cuda.empty_cache()
        count = sum(len(text.split()) for _, text in rows)
        if method == 'ctc':
            progress('ctc', len(state['words']), state['offset'], len(pcm))
        else:
            progress('audio', count, 0, len(pcm))
        extractor = SeamlessM4TFeatureExtractor.from_pretrained(MODEL, local_files_only=True)
        model = Wav2Vec2BertForCTC.from_pretrained(MODEL, local_files_only=True, use_safetensors=True).eval()
        # Не занимаем видеопамять при её нехватке. CPU остаётся резервным вариантом.
        if gpu:
            try:
                if torch.cuda.mem_get_info()[0] >= 5 * 1024**3:
                    model.to('cuda')
            except RuntimeError:
                model.cpu()
                torch.cuda.empty_cache()
        if method != 'ctc':
            state['words'] = align(acoustic(model, extractor, pcm, torch, np, count), rows, {v: k for k, v in vocab.items()}, np)
            progress('done', len(state['words']), 1, 1)
            state['complete'] = True
            state['device'] = model.device.type
            state['offset'] = len(pcm)
            state.pop('recognized', None)
            save(cache, state)
        for start in range(state['offset'], len(pcm), STEP):
            try:
                words = decode(model, extractor, vocab, pcm, start, torch)
            except torch.cuda.OutOfMemoryError:
                model.cpu()
                torch.cuda.empty_cache()
                words = decode(model, extractor, vocab, pcm, start, torch)
            state['device'] = model.device.type
            for word in words:
                if state['words'] and state['words'][-1][1] > word[0]:
                    if state['words'][-1][2] == word[2]:
                        continue
                    state['words'][-1][1] = word[0]
                state['words'].append(word)
            state['offset'] = min(start + STEP, len(pcm))
            state['complete'] = state['offset'] == len(pcm)
            progress('ctc', len(state['words']), state['offset'], len(pcm))
            save(cache, state)
    print(cache.name)


run(Path(sys.argv[1]))
