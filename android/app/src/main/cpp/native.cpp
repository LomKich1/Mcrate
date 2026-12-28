#include <jni.h>
#include <whisper.h>
#include <algorithm>
#include <atomic>
#include <string>
#include <vector>

struct Session {
    whisper_context *ctx;
    std::atomic<bool> stopped{false};
    int lang = -1;
    explicit Session(whisper_context *c) : ctx(c) {}
    ~Session() { whisper_free(ctx); }
};

#define JNI_METHOD(name) extern "C" JNIEXPORT name JNICALL
JNI_METHOD(jlong) Java_dev_mcrate_android_Whisper_open(JNIEnv *env, jobject, jstring path) {
    const char *file = env->GetStringUTFChars(path, nullptr);
    if (!file) return 0;
    whisper_log_set([](ggml_log_level, const char *, void *) {}, nullptr);
    auto cfg = whisper_context_default_params();
    cfg.use_gpu = false;
    auto *ctx = whisper_init_from_file_with_params(file, cfg);
    env->ReleaseStringUTFChars(path, file);
    return ctx ? reinterpret_cast<jlong>(new Session(ctx)) : 0;
}

JNI_METHOD(void) Java_dev_mcrate_android_Whisper_cancel(JNIEnv *, jobject, jlong ptr) {
    reinterpret_cast<Session *>(ptr)->stopped.store(true);
}

JNI_METHOD(void) Java_dev_mcrate_android_Whisper_close(JNIEnv *, jobject, jlong ptr) {
    delete reinterpret_cast<Session *>(ptr);
}

// Сначала соединяем фрагменты UTF-8: один токен может содержать только часть буквы.
static std::string words(whisper_context *ctx) {
    std::string result;
    for (int i = 0; i < whisper_full_n_segments(ctx); ++i) {
        std::string word;
        int64_t begin = 0, end = 0;
        auto emit = [&]() {
            if (!word.empty()) result += std::to_string(begin * 10) + "\t" + std::to_string(end * 10) + "\t" + word + "\n";
            word.clear();
        };
        for (int j = 0; j < whisper_full_n_tokens(ctx, i); ++j) {
            auto data = whisper_full_get_token_data(ctx, i, j);
            if (data.id >= whisper_token_eot(ctx)) continue;
            const char *token = whisper_full_get_token_text(ctx, i, j);
            for (; *token; ++token) {
                if (static_cast<unsigned char>(*token) <= 32) { emit(); continue; }
                if (word.empty()) begin = std::max<int64_t>(0, data.t0);
                end = std::max(begin, data.t1);
                word += *token;
            }
        }
        emit();
    }
    return result;
}

JNI_METHOD(jbyteArray) Java_dev_mcrate_android_Whisper_decode(JNIEnv *env, jobject, jlong ptr, jfloatArray pcm) {
    auto *s = reinterpret_cast<Session *>(ptr);
    std::vector<float> audio(env->GetArrayLength(pcm));
    env->GetFloatArrayRegion(pcm, 0, audio.size(), audio.data());
    if (env->ExceptionCheck()) return nullptr;
    auto p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    // На SM8635 пятый поток уже замедляет распознавание. Базовая сборка оставляет три.
    p.n_threads = MCRATE_WHISPER_THREADS;
    p.language = s->lang < 0 ? "auto" : whisper_lang_str(s->lang);
    p.no_context = true;
    p.token_timestamps = true;
    p.print_progress = p.print_realtime = p.print_timestamps = false;
    p.temperature_inc = 0;
    p.suppress_nst = true;
    p.abort_callback = [](void *data) { return static_cast<Session *>(data)->stopped.load(); };
    p.abort_callback_user_data = s;
    if (whisper_full(s->ctx, p, audio.data(), audio.size()) != 0 || s->stopped.load()) return nullptr;
    auto text = words(s->ctx);
    if (!text.empty()) s->lang = whisper_full_lang_id(s->ctx);
    auto out = env->NewByteArray(text.size());
    if (out) env->SetByteArrayRegion(out, 0, text.size(), reinterpret_cast<const jbyte *>(text.data()));
    return out;
}
