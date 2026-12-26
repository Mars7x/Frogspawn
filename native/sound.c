/* The game's end of the line its sound goes through: a device of ALSA's, which
   everything that plays or records in Java ends up at. The other end, and what
   the shared memory has, is crates/frogspawn-sound.

   Kept in C: ALSA's headers have what a device is, and it's opened by ALSA. */
#define _GNU_SOURCE
#include <alsa/asoundlib.h>
#include <alsa/pcm_external.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

/* The start of the shared memory. */
struct shared {
    _Alignas(64) _Atomic uint32_t written;
    _Alignas(64) _Atomic uint32_t read;
    _Alignas(64) _Atomic uint32_t base;
    _Atomic uint32_t running;
};
#define SOUND 4096

struct sound {
    snd_pcm_ioplug_t io;
    int line, bell;
    struct shared *shared;
    size_t size;
    uint32_t frames;
    size_t stride;
    /* How far the other end is, and all it's done since this was prepared. */
    uint32_t seen;
    uint64_t gone;
    /* Where what's heard began then, in the shared memory's count. */
    uint32_t origin;
    snd_pcm_uframes_t boundary, wakes;
};

static int hears(struct sound *sound) { return sound->io.stream == SND_PCM_STREAM_CAPTURE; }

static void hang_up(struct sound *sound)
{
    if (sound->shared) munmap(sound->shared, sound->size);
    if (sound->line >= 0) close(sound->line);
    if (sound->bell >= 0) close(sound->bell);
    sound->shared = NULL;
    sound->line = sound->bell = -1;
}

/* The socket's path may be longer than an address has room for, so it's found
   by its folder. */
static int call(void)
{
    const char *path = getenv("FROGSPAWN_SOUND");
    const char *name = path ? strrchr(path, '/') : NULL;
    if (!name) return -ENODEV;
    char *folder = strndup(path, name - path);
    if (!folder) return -ENOMEM;
    int in = open(folder, O_PATH | O_DIRECTORY | O_CLOEXEC);
    free(folder);
    if (in < 0) return -errno;
    struct sockaddr_un to = {.sun_family = AF_UNIX};
    snprintf(to.sun_path, sizeof to.sun_path, "/proc/self/fd/%d%s", in, name);
    int line = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    int result = line < 0 || connect(line, (struct sockaddr *)&to, sizeof to) < 0 ? -errno : line;
    if (result < 0 && line >= 0) close(line);
    close(in);
    return result;
}

static int sound_hw_params(snd_pcm_ioplug_t *io, snd_pcm_hw_params_t *params)
{
    struct sound *sound = io->private_data;
    hang_up(sound);
    int line = call();
    if (line < 0) return line;
    sound->line = line;
    sound->stride = snd_pcm_format_size(io->format, io->channels);
    uint32_t words[6] = {
        0x31475246, /* FRG1 */
        hears(sound), io->format == SND_PCM_FORMAT_FLOAT_LE,
        io->channels, io->rate, io->buffer_size,
    };
    struct timeval wait = {.tv_sec = 5};
    setsockopt(line, SOL_SOCKET, SO_RCVTIMEO, &wait, sizeof wait);
    if (send(line, words, sizeof words, MSG_NOSIGNAL) != sizeof words) goto failed;

    union {
        struct cmsghdr header;
        char room[CMSG_SPACE(2 * sizeof(int))];
    } control;
    struct iovec part = {&sound->frames, sizeof sound->frames};
    struct msghdr message = {
        .msg_iov = &part, .msg_iovlen = 1,
        .msg_control = &control, .msg_controllen = sizeof control,
    };
    if (recvmsg(line, &message, MSG_CMSG_CLOEXEC) != sizeof sound->frames) goto failed;
    struct cmsghdr *header = CMSG_FIRSTHDR(&message);
    if (!header || header->cmsg_type != SCM_RIGHTS || header->cmsg_len != CMSG_LEN(2 * sizeof(int)))
        goto failed;
    int files[2];
    memcpy(files, CMSG_DATA(header), sizeof files);
    sound->bell = files[1];
    sound->size = SOUND + sound->frames * sound->stride;
    void *at = mmap(NULL, sound->size, PROT_READ | PROT_WRITE, MAP_SHARED, files[0], 0);
    close(files[0]);
    if (at == MAP_FAILED) goto failed;
    sound->shared = at;
    io->poll_fd = sound->bell;
    io->poll_events = POLLIN;
    return snd_pcm_ioplug_reinit_status(io);
failed:
    hang_up(sound);
    return -EIO;
}

static int sound_hw_free(snd_pcm_ioplug_t *io)
{
    hang_up(io->private_data);
    return 0;
}

static int sound_sw_params(snd_pcm_ioplug_t *io, snd_pcm_sw_params_t *params)
{
    struct sound *sound = io->private_data;
    snd_pcm_sw_params_get_boundary(params, &sound->boundary);
    snd_pcm_sw_params_get_avail_min(params, &sound->wakes);
    return 0;
}

static void ring(struct sound *sound)
{
    uint64_t one = 1;
    if (write(sound->bell, &one, sizeof one) < 0) return;
}

static int sound_prepare(snd_pcm_ioplug_t *io)
{
    struct sound *sound = io->private_data;
    if (!sound->shared) return -EBADFD;
    sound->shared->running = 0;
    if (hears(sound)) {
        sound->seen = sound->shared->written;
        sound->shared->read = sound->origin = sound->seen;
    } else {
        sound->seen = sound->shared->written;
        sound->shared->base = sound->seen;
    }
    sound->gone = 0;
    ring(sound);
    return 0;
}

static int sound_start(snd_pcm_ioplug_t *io)
{
    struct sound *sound = io->private_data;
    sound->shared->running = 1;
    return 0;
}

static int sound_stop(snd_pcm_ioplug_t *io)
{
    struct sound *sound = io->private_data;
    if (sound->shared) sound->shared->running = 0;
    return 0;
}

/* How much of what was heard has been taken. ALSA can be given the same part
   more than once before it's done with it, so only ALSA knows. */
static uint32_t taken(struct sound *sound)
{
    return sound->shared->read = sound->origin + (uint32_t)sound->io.appl_ptr;
}

/* How far the other end has come since this was prepared. */
static uint64_t gone(struct sound *sound)
{
    uint32_t now = hears(sound) ? sound->shared->written : sound->shared->read;
    int32_t further = now - sound->seen;
    if (further > 0) {
        sound->seen = now;
        sound->gone += further;
    }
    return sound->gone;
}

static snd_pcm_sframes_t sound_pointer(snd_pcm_ioplug_t *io)
{
    struct sound *sound = io->private_data;
    if (!sound->shared) return -EBADFD;
    /* The other end is gone: the game's being closed. */
    struct pollfd line = {sound->line, POLLIN, 0};
    if (poll(&line, 1, 0) > 0) return -ENODEV;
    uint64_t at = gone(sound);
    /* More was heard than there's room for. */
    if (hears(sound) && sound->shared->written - taken(sound) > io->buffer_size)
        return -EPIPE;
    return at % sound->boundary;
}

static snd_pcm_sframes_t sound_transfer(snd_pcm_ioplug_t *io, const snd_pcm_channel_area_t *areas,
                                        snd_pcm_uframes_t offset, snd_pcm_uframes_t size)
{
    struct sound *sound = io->private_data;
    char *theirs = (char *)areas->addr + (areas->first + areas->step * offset) / 8;
    uint32_t from = hears(sound) ? taken(sound) : sound->shared->written;
    for (snd_pcm_uframes_t done = 0; done < size;) {
        uint32_t start = (from + done) & (sound->frames - 1);
        snd_pcm_uframes_t part = size - done;
        if (part > sound->frames - start) part = sound->frames - start;
        char *ours = (char *)sound->shared + SOUND + start * sound->stride;
        if (hears(sound))
            memcpy(theirs + done * sound->stride, ours, part * sound->stride);
        else
            memcpy(ours, theirs + done * sound->stride, part * sound->stride);
        done += part;
    }
    if (!hears(sound)) sound->shared->written = from + size;
    return size;
}

static int sound_poll_revents(snd_pcm_ioplug_t *io, struct pollfd *files, unsigned int count,
                              unsigned short *events)
{
    struct sound *sound = io->private_data;
    *events = 0;
    if (!sound->shared) return -EBADFD;
    uint64_t rung;
    if (read(sound->bell, &rung, sizeof rung) < 0 && errno != EAGAIN) return -errno;
    snd_pcm_sframes_t ready;
    if (hears(sound))
        ready = (int32_t)(sound->shared->written - taken(sound));
    else {
        gone(sound);
        ready = io->buffer_size - (int32_t)(sound->shared->written - sound->seen);
    }
    if (ready >= (snd_pcm_sframes_t)sound->wakes) {
        *events = hears(sound) ? POLLIN : POLLOUT;
        /* Still so the next time it's asked. */
        ring(sound);
    }
    return 0;
}

static int sound_close(snd_pcm_ioplug_t *io)
{
    struct sound *sound = io->private_data;
    hang_up(sound);
    free(sound);
    return 0;
}

static const snd_pcm_ioplug_callback_t callbacks = {
    .start = sound_start,
    .stop = sound_stop,
    .pointer = sound_pointer,
    .transfer = sound_transfer,
    .close = sound_close,
    .hw_params = sound_hw_params,
    .hw_free = sound_hw_free,
    .sw_params = sound_sw_params,
    .prepare = sound_prepare,
    .poll_revents = sound_poll_revents,
};

SND_PCM_PLUGIN_DEFINE_FUNC(frogspawn)
{
    if (!getenv("FROGSPAWN_SOUND")) return -ENODEV;
    struct sound *sound = calloc(1, sizeof *sound);
    if (!sound) return -ENOMEM;
    /* There's always a bell to wait on, though it's silent till it's opened. */
    sound->line = sound->bell = -1;
    sound->wakes = 1;
    sound->boundary = 1ul << 30;
    sound->io.version = SND_PCM_IOPLUG_VERSION;
    sound->io.name = "Frogspawn";
    sound->io.flags = SND_PCM_IOPLUG_FLAG_BOUNDARY_WA | SND_PCM_IOPLUG_FLAG_MONOTONIC;
    sound->io.poll_fd = -1;
    sound->io.poll_events = POLLIN;
    sound->io.callback = &callbacks;
    sound->io.private_data = sound;
    int result = snd_pcm_ioplug_create(&sound->io, name, stream, mode);
    if (result < 0) {
        free(sound);
        return result;
    }

    static const unsigned int accesses[] = {SND_PCM_ACCESS_MMAP_INTERLEAVED,
                                            SND_PCM_ACCESS_RW_INTERLEAVED};
    static const unsigned int formats[] = {SND_PCM_FORMAT_S16_LE, SND_PCM_FORMAT_FLOAT_LE};
    snd_pcm_ioplug_t *io = &sound->io;
    if ((result = snd_pcm_ioplug_set_param_list(io, SND_PCM_IOPLUG_HW_ACCESS, 2, accesses)) < 0 ||
        (result = snd_pcm_ioplug_set_param_list(io, SND_PCM_IOPLUG_HW_FORMAT, 2, formats)) < 0 ||
        (result = snd_pcm_ioplug_set_param_minmax(io, SND_PCM_IOPLUG_HW_CHANNELS, 1, 8)) < 0 ||
        (result = snd_pcm_ioplug_set_param_minmax(io, SND_PCM_IOPLUG_HW_RATE, 4000, 384000)) < 0 ||
        (result = snd_pcm_ioplug_set_param_minmax(io, SND_PCM_IOPLUG_HW_PERIOD_BYTES, 64, 1 << 18)) < 0 ||
        (result = snd_pcm_ioplug_set_param_minmax(io, SND_PCM_IOPLUG_HW_BUFFER_BYTES, 512, 1 << 19)) < 0 ||
        (result = snd_pcm_ioplug_set_param_minmax(io, SND_PCM_IOPLUG_HW_PERIODS, 2, 1024)) < 0) {
        snd_pcm_ioplug_delete(io);
        return result;
    }
    *pcmp = io->pcm;
    return 0;
}
SND_PCM_PLUGIN_SYMBOL(frogspawn)
