// The device owns the callback thread. Only PCM crosses between this thread
// and the network worker. Never allocate, block or call the codec in audio I/O.
#define MA_NO_DECODING
#define MA_NO_ENCODING
#define MA_NO_RESOURCE_MANAGER
#define MA_NO_NODE_GRAPH
#define MA_NO_ENGINE
#define MA_NO_GENERATION
#define MA_NO_NULL
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"

#define SAMPLES 960
typedef struct {
    ma_device device;
    ma_pcm_rb microphone;
    ma_pcm_rb speakers;
} voice_io;

static void write_pcm(ma_pcm_rb *rb, const ma_int16 *input, ma_uint32 count) {
    if (ma_pcm_rb_available_write(rb) < count) return;
    while (count > 0) {
        void *buf;
        ma_uint32 n = count;
        if (ma_pcm_rb_acquire_write(rb, &n, &buf) != MA_SUCCESS || n == 0) return;
        memcpy(buf, input, n * sizeof(*input));
        ma_pcm_rb_commit_write(rb, n);
        input += n;
        count -= n;
    }
}

static void read_pcm(ma_pcm_rb *rb, ma_int16 *output, ma_uint32 count) {
    while (count > 0) {
        void *buf;
        ma_uint32 n = count;
        if (ma_pcm_rb_acquire_read(rb, &n, &buf) != MA_SUCCESS || n == 0) break;
        memcpy(output, buf, n * sizeof(*output));
        ma_pcm_rb_commit_read(rb, n);
        output += n;
        count -= n;
    }
    if (count) memset(output, 0, count * sizeof(*output));
}

static void callback(ma_device *device, void *out, const void *in, ma_uint32 n) {
    voice_io *io = device->pUserData;
    if (in) write_pcm(&io->microphone, in, n);
    if (out) read_pcm(&io->speakers, out, n);
}

voice_io *voice_open(int capture) {
    voice_io *io = calloc(1, sizeof(*io));
    if (!io) return NULL;
    ma_device_config cfg = ma_device_config_init(capture ? ma_device_type_duplex : ma_device_type_playback);
    cfg.playback.format = cfg.capture.format = ma_format_s16;
    cfg.playback.channels = cfg.capture.channels = 1;
    cfg.sampleRate = 48000;
    cfg.periodSizeInFrames = SAMPLES / 2;
    cfg.dataCallback = callback;
    cfg.pUserData = io;
    if (ma_pcm_rb_init(ma_format_s16, 1, 4*SAMPLES, NULL, NULL, &io->microphone) != MA_SUCCESS) goto fail;
    if (ma_pcm_rb_init(ma_format_s16, 1, 4*SAMPLES, NULL, NULL, &io->speakers) != MA_SUCCESS) goto mic;
    if (ma_device_init(NULL, &cfg, &io->device) != MA_SUCCESS) goto spk;
    if (ma_device_start(&io->device) == MA_SUCCESS) return io;
    ma_device_uninit(&io->device);
spk:
    ma_pcm_rb_uninit(&io->speakers);
mic:
    ma_pcm_rb_uninit(&io->microphone);
fail:
    free(io);
    return NULL;
}

void voice_close(voice_io *io) {
    ma_device_uninit(&io->device);
    ma_pcm_rb_uninit(&io->microphone);
    ma_pcm_rb_uninit(&io->speakers);
    free(io);
}

int voice_read(voice_io *io, ma_int16 *out, int flush) {
    ma_uint32 available = ma_pcm_rb_available_read(&io->microphone);
    if (flush) {
        ma_pcm_rb_seek_read(&io->microphone, available);
        return 0;
    }
    if (available < SAMPLES) return 0;
    // Bound latency after a stall without dropping partial frames in normal use.
    if (available >= 3*SAMPLES) ma_pcm_rb_seek_read(&io->microphone, available - SAMPLES);
    read_pcm(&io->microphone, out, SAMPLES);
    return 1;
}

void voice_play(voice_io *io, const ma_int16 *in) {
    write_pcm(&io->speakers, in, SAMPLES);
}

int voice_running(voice_io *io) { return ma_device_is_started(&io->device); }
