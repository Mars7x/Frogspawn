/* The game's end of the line its camera comes through: a /dev/video0 that isn't
   there, for mods that show whoever plays. Loaded before the C library, whose
   few functions that a camera is used with are looked at here first. The other
   end, and what the shared memory has, is crates/frogspawn-sound.

   Its file is the bell that's rung for each picture, so waiting for one works
   by itself. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/videodev2.h>
#include <poll.h>
#include <pthread.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/eventfd.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define NAME "/dev/video0"
#define MOST 8
#define COUNT 4
#define PICTURES 4096
enum { GAMES, WAITING, FULL };

/* The start of the shared memory. */
struct shared {
    struct {
        _Alignas(64) _Atomic uint32_t state;
        _Atomic uint32_t number;
    } each[COUNT];
    _Alignas(512) _Atomic uint32_t running;
};
_Static_assert(offsetof(struct shared, each[1]) == 64, "as in frames.rs");
_Static_assert(offsetof(struct shared, running) == 512, "as in frames.rs");

struct camera {
    /* Its file, or 0. Nothing here is ever the first one a program has. */
    _Atomic int file;
    /* Whose it is. A program that's being started has it too for a moment. */
    pid_t owner;
    int line, memory, waits;
    uint32_t width, height, rate, count;
    struct shared *shared;
};

static struct camera cameras[MOST];
static _Atomic int open_ones;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;

static struct camera *find(int file)
{
    if (!open_ones || file <= 0) return NULL;
    for (int at = 0; at < MOST; at++)
        if (cameras[at].file == file) return &cameras[at];
    return NULL;
}

static uint32_t page(uint32_t bytes) { return (bytes + 4095) & ~4095u; }
static uint32_t bytes(struct camera *camera) { return camera->width * camera->height * 2; }

static int failed(int why)
{
    errno = why;
    return -1;
}

static int camera_open(int flags)
{
    if (!getenv("FROGSPAWN_SOUND")) return failed(ENOENT);
    pthread_mutex_lock(&lock);
    struct camera *camera = NULL;
    for (int at = 0; at < MOST && !camera; at++)
        if (!cameras[at].file) camera = &cameras[at];
    int file = camera ? eventfd(0, EFD_NONBLOCK | (flags & O_CLOEXEC ? EFD_CLOEXEC : 0)) : failed(EBUSY);
    if (file > 0) {
        *camera = (struct camera){
            .line = -1, .memory = -1, .waits = !(flags & O_NONBLOCK),
            .width = 640, .height = 480, .rate = 30, .owner = getpid(),
        };
        camera->file = file;
        open_ones++;
    }
    pthread_mutex_unlock(&lock);
    return file;
}

static void hang_up(struct camera *camera)
{
    if (camera->shared) {
        camera->shared->running = 0;
        munmap(camera->shared, PICTURES);
    }
    if (camera->line >= 0) syscall(SYS_close, camera->line);
    if (camera->memory >= 0) syscall(SYS_close, camera->memory);
    camera->shared = NULL;
    camera->line = camera->memory = -1;
    camera->count = 0;
}

/* The socket's path may be longer than an address has room for, so it's found
   by its folder. */
static int call(void)
{
    const char *path = getenv("FROGSPAWN_SOUND");
    const char *name = path ? strrchr(path, '/') : NULL;
    if (!name) return -1;
    char *folder = strndup(path, name - path);
    if (!folder) return -1;
    int in = syscall(SYS_openat, AT_FDCWD, folder, O_PATH | O_DIRECTORY | O_CLOEXEC, 0);
    free(folder);
    if (in < 0) return -1;
    struct sockaddr_un to = {.sun_family = AF_UNIX};
    snprintf(to.sun_path, sizeof to.sun_path, "/proc/self/fd/%d%s", in, name);
    int line = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (line >= 0 && connect(line, (struct sockaddr *)&to, sizeof to) < 0) {
        syscall(SYS_close, line);
        line = -1;
    }
    syscall(SYS_close, in);
    return line;
}

/* Gets the memory for pictures of the size that's set. */
static int prepare(struct camera *camera)
{
    int line = camera->line = call();
    if (line < 0) return failed(EIO);
    uint32_t words[6] = {
        0x32475246, /* FRG2 */
        camera->width, camera->height, camera->rate,
    };
    struct timeval wait = {.tv_sec = 5};
    setsockopt(line, SOL_SOCKET, SO_RCVTIMEO, &wait, sizeof wait);
    union {
        struct cmsghdr header;
        char room[CMSG_SPACE(2 * sizeof(int))];
    } control;
    uint32_t count;
    struct iovec part = {&count, sizeof count};
    struct msghdr message = {
        .msg_iov = &part, .msg_iovlen = 1,
        .msg_control = &control, .msg_controllen = sizeof control,
    };
    struct cmsghdr *header = NULL;
    if (send(line, words, sizeof words, MSG_NOSIGNAL) == sizeof words
        && recvmsg(line, &message, MSG_CMSG_CLOEXEC) == sizeof count)
        header = CMSG_FIRSTHDR(&message);
    if (!header || header->cmsg_type != SCM_RIGHTS || header->cmsg_len != CMSG_LEN(2 * sizeof(int))) {
        hang_up(camera);
        return failed(EIO);
    }
    int files[2];
    memcpy(files, CMSG_DATA(header), sizeof files);
    camera->memory = files[0];
    void *at = mmap(NULL, PICTURES, PROT_READ | PROT_WRITE, MAP_SHARED, camera->memory, 0);
    int keeps = fcntl(camera->file, F_GETFD) & FD_CLOEXEC ? O_CLOEXEC : 0;
    int put = at == MAP_FAILED ? -1 : dup3(files[1], camera->file, keeps);
    syscall(SYS_close, files[1]);
    if (at != MAP_FAILED) camera->shared = at;
    if (put < 0) {
        hang_up(camera);
        return failed(EIO);
    }
    return 0;
}

static void stop(struct camera *camera)
{
    if (!camera->shared) return;
    camera->shared->running = 0;
    for (int at = 0; at < COUNT; at++) camera->shared->each[at].state = GAMES;
    uint64_t rung;
    while (read(camera->file, &rung, sizeof rung) > 0) {}
}

static void describe(struct camera *camera, struct v4l2_buffer *buffer, uint32_t at)
{
    uint32_t state = camera->shared->each[at].state;
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    *buffer = (struct v4l2_buffer){
        .index = at,
        .type = V4L2_BUF_TYPE_VIDEO_CAPTURE,
        .bytesused = bytes(camera),
        .flags = V4L2_BUF_FLAG_MAPPED | V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC
            | (state == WAITING ? V4L2_BUF_FLAG_QUEUED : state == FULL ? V4L2_BUF_FLAG_DONE : 0),
        .field = V4L2_FIELD_NONE,
        .timestamp = {now.tv_sec, now.tv_nsec / 1000},
        .sequence = camera->shared->each[at].number,
        .memory = V4L2_MEMORY_MMAP,
        .m.offset = at * page(bytes(camera)),
        .length = page(bytes(camera)),
    };
}

/* Whether there's another picture to take. */
static int more(struct camera *camera)
{
    for (int at = 0; at < COUNT; at++)
        if (camera->shared->each[at].state == FULL) return 1;
    return 0;
}

/* The oldest one that's full. Waits for it without the lock, so that another
   thread can stop. */
static int take(struct camera *camera, struct v4l2_buffer *buffer)
{
    for (;;) {
        if (!camera->shared || !camera->shared->running) return failed(EINVAL);
        uint64_t rung;
        if (read(camera->file, &rung, sizeof rung) == sizeof rung) {
            int oldest = -1;
            for (int at = 0; at < COUNT; at++) {
                if (camera->shared->each[at].state != FULL) continue;
                if (oldest < 0 || (int32_t)(camera->shared->each[at].number
                                            - camera->shared->each[oldest].number) < 0)
                    oldest = at;
            }
            if (oldest >= 0) {
                camera->shared->each[oldest].state = GAMES;
                /* It rang once for all that came: again, or the rest would
                   each wait for the next to come. */
                rung = 1;
                if (more(camera) && write(camera->file, &rung, sizeof rung) < 0) {}
                describe(camera, buffer, oldest);
                return 0;
            }
            continue;
        }
        if (!camera->waits) return failed(EAGAIN);
        struct pollfd one = {camera->file, POLLIN, 0};
        pthread_mutex_unlock(&lock);
        poll(&one, 1, 100);
        pthread_mutex_lock(&lock);
    }
}

static uint32_t within(uint32_t value, uint32_t least, uint32_t most)
{
    return value < least ? least : value > most ? most : value;
}

static void fill(struct v4l2_format *format, uint32_t width, uint32_t height)
{
    format->fmt.pix = (struct v4l2_pix_format){
        .width = width, .height = height,
        .pixelformat = V4L2_PIX_FMT_YUYV,
        .field = V4L2_FIELD_NONE,
        .bytesperline = width * 2, .sizeimage = width * height * 2,
        .colorspace = V4L2_COLORSPACE_SRGB,
    };
}

static const struct v4l2_frmsize_discrete SIZES[] = {
    {640, 480}, {320, 240}, {640, 360}, {800, 600}, {1280, 720}, {1920, 1080},
};

static int control(struct camera *camera, unsigned long what, void *with)
{
    const uint32_t capture = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    switch (what) {
    case VIDIOC_QUERYCAP: {
        const uint32_t can = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING;
        *(struct v4l2_capability *)with = (struct v4l2_capability){
            .driver = "frogspawn", .card = "Camera", .bus_info = "platform:frogspawn",
            .version = 6 << 16, .capabilities = can | V4L2_CAP_DEVICE_CAPS, .device_caps = can,
        };
        return 0;
    }
    case VIDIOC_ENUMINPUT: {
        struct v4l2_input *input = with;
        if (input->index) return failed(EINVAL);
        *input = (struct v4l2_input){.name = "Camera", .type = V4L2_INPUT_TYPE_CAMERA};
        return 0;
    }
    case VIDIOC_G_INPUT: *(int *)with = 0; return 0;
    case VIDIOC_S_INPUT: return *(int *)with ? failed(EINVAL) : 0;
    case VIDIOC_ENUM_FMT: {
        struct v4l2_fmtdesc *one = with;
        if (one->index || one->type != capture) return failed(EINVAL);
        *one = (struct v4l2_fmtdesc){
            .type = capture, .description = "YUYV 4:2:2", .pixelformat = V4L2_PIX_FMT_YUYV,
        };
        return 0;
    }
    case VIDIOC_ENUM_FRAMESIZES: {
        struct v4l2_frmsizeenum *one = with;
        if (one->index >= sizeof SIZES / sizeof *SIZES || one->pixel_format != V4L2_PIX_FMT_YUYV)
            return failed(EINVAL);
        one->type = V4L2_FRMSIZE_TYPE_DISCRETE;
        one->discrete = SIZES[one->index];
        return 0;
    }
    case VIDIOC_ENUM_FRAMEINTERVALS: {
        struct v4l2_frmivalenum *one = with;
        if (one->index || one->pixel_format != V4L2_PIX_FMT_YUYV) return failed(EINVAL);
        one->type = V4L2_FRMIVAL_TYPE_DISCRETE;
        one->discrete = (struct v4l2_fract){1, 30};
        return 0;
    }
    case VIDIOC_G_FMT:
    case VIDIOC_TRY_FMT:
    case VIDIOC_S_FMT: {
        struct v4l2_format *format = with;
        if (format->type != capture) return failed(EINVAL);
        uint32_t width = camera->width, height = camera->height;
        if (what != VIDIOC_G_FMT) {
            width = within(format->fmt.pix.width, 160, 1920) & ~1u;
            height = within(format->fmt.pix.height, 120, 1080) & ~1u;
        }
        if (what == VIDIOC_S_FMT) {
            if (camera->count) return failed(EBUSY);
            camera->width = width;
            camera->height = height;
        }
        fill(format, width, height);
        return 0;
    }
    case VIDIOC_G_PARM:
    case VIDIOC_S_PARM: {
        struct v4l2_streamparm *some = with;
        if (some->type != capture) return failed(EINVAL);
        struct v4l2_fract each = some->parm.capture.timeperframe;
        if (what == VIDIOC_S_PARM && each.numerator && each.denominator)
            camera->rate = within(each.denominator / each.numerator, 1, 60);
        some->parm.capture = (struct v4l2_captureparm){
            .capability = V4L2_CAP_TIMEPERFRAME,
            .timeperframe = {1, camera->rate}, .readbuffers = COUNT,
        };
        return 0;
    }
    case VIDIOC_REQBUFS: {
        struct v4l2_requestbuffers *some = with;
        if (some->type != capture || some->memory != V4L2_MEMORY_MMAP) return failed(EINVAL);
        if (camera->count) {
            stop(camera);
            hang_up(camera);
        }
        if (some->count) {
            if (prepare(camera) < 0) return -1;
            camera->count = some->count = COUNT;
        }
        some->capabilities = V4L2_BUF_CAP_SUPPORTS_MMAP;
        return 0;
    }
    case VIDIOC_QUERYBUF:
    case VIDIOC_QBUF: {
        struct v4l2_buffer *buffer = with;
        uint32_t at = buffer->index;
        if (buffer->type != capture || at >= camera->count) return failed(EINVAL);
        if (what == VIDIOC_QBUF) {
            if (camera->shared->each[at].state != GAMES) return failed(EINVAL);
            camera->shared->each[at].state = WAITING;
        }
        describe(camera, buffer, at);
        return 0;
    }
    case VIDIOC_DQBUF: return take(camera, with);
    case VIDIOC_STREAMON:
        if (!camera->count) return failed(EINVAL);
        camera->shared->running = 1;
        return 0;
    case VIDIOC_STREAMOFF: stop(camera); return 0;
    case VIDIOC_QUERYCTRL:
    case VIDIOC_G_CTRL:
    case VIDIOC_S_CTRL: return failed(EINVAL);
    default: return failed(ENOTTY);
    }
}

/* What the C library has, but for our camera. */

static int opens(int in, const char *path, int flags, int mode)
{
    if (path && !strcmp(path, NAME)) return camera_open(flags);
    return syscall(SYS_openat, in, path, flags, mode);
}

#define MODE(flags)                                               \
    int mode = 0;                                                 \
    if ((flags) & (O_CREAT | (O_TMPFILE & ~O_DIRECTORY))) {       \
        va_list rest;                                             \
        va_start(rest, flags);                                    \
        mode = va_arg(rest, int);                                 \
        va_end(rest);                                             \
    }

int open(const char *path, int flags, ...) { MODE(flags) return opens(AT_FDCWD, path, flags, mode); }
int open64(const char *path, int flags, ...) { MODE(flags) return opens(AT_FDCWD, path, flags, mode); }
int openat(int in, const char *path, int flags, ...) { MODE(flags) return opens(in, path, flags, mode); }
int openat64(int in, const char *path, int flags, ...) { MODE(flags) return opens(in, path, flags, mode); }
int __open_2(const char *path, int flags) { return opens(AT_FDCWD, path, flags, 0); }
int __open64_2(const char *path, int flags) { return opens(AT_FDCWD, path, flags, 0); }

int close(int file)
{
    struct camera *camera = find(file);
    /* Closing its own copy of the file is all another process does: this
       memory may still be ours. */
    if (camera && camera->owner == getpid()) {
        pthread_mutex_lock(&lock);
        camera = find(file);
        if (camera) {
            hang_up(camera);
            camera->file = 0;
            open_ones--;
        }
        pthread_mutex_unlock(&lock);
    }
    return syscall(SYS_close, file);
}

int ioctl(int file, unsigned long what, ...)
{
    va_list rest;
    va_start(rest, what);
    void *with = va_arg(rest, void *);
    va_end(rest);
    if (!find(file)) return syscall(SYS_ioctl, file, what, with);
    pthread_mutex_lock(&lock);
    struct camera *camera = find(file);
    /* Some have it as a number with a sign. */
    int result = camera ? control(camera, (uint32_t)what, with) : failed(EBADF);
    pthread_mutex_unlock(&lock);
    return result;
}

void *mmap(void *at, size_t size, int may, int flags, int file, off_t from)
{
    if (!find(file)) return (void *)syscall(SYS_mmap, at, size, may, flags, file, from);
    pthread_mutex_lock(&lock);
    struct camera *camera = find(file);
    /* Past the numbers, and no further than its pictures. */
    uint64_t all = camera ? (uint64_t)page(bytes(camera)) * camera->count : 0;
    void *result = MAP_FAILED;
    if (from < 0 || size > all || (uint64_t)from > all - size) errno = EINVAL;
    else result = (void *)syscall(SYS_mmap, at, size, may, flags, camera->memory, from + PICTURES);
    pthread_mutex_unlock(&lock);
    return result;
}
void *mmap64(void *at, size_t size, int may, int flags, int file, off_t from)
{
    return mmap(at, size, may, flags, file, from);
}
