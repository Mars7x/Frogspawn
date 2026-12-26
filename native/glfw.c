/* Stands in front of GLFW, the library older versions of the game open their
   window with, for the few things that differ inside Frogspawn's window. Java
   looks each function up here first and then in GLFW, which this is linked to.

   Kept in C: it has to be found before GLFW by name, which Rust can't do
   without naming all of GLFW's functions. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stddef.h>

#define REAL(type, name) ((type)dlsym(RTLD_NEXT, name))

/* Wayland has no answer for these, and the game stops at GLFW's error. */
void glfwSetWindowIcon(void *window, int count, const void *images) {}
void glfwSetWindowPos(void *window, int x, int y) {}
void glfwFocusWindow(void *window) {}
void glfwGetWindowPos(void *window, int *x, int *y)
{
    if (x) *x = 0;
    if (y) *y = 0;
}

typedef void (*size_callback)(void *, int, int);
typedef void (*letter_callback)(void *, unsigned int, int);

/* What each window is told: a mod may open one of its own. */
static struct window {
    void *at;
    size_callback told;
    letter_callback typed;
    int tell;
} windows[16];

/* What's kept for a window, or a free place for one that's new. */
static struct window *kept(void *window)
{
    struct window *empty = NULL;
    for (size_t at = 0; at < sizeof windows / sizeof *windows; at++) {
        if (windows[at].at == window) return &windows[at];
        if (!windows[at].at && !empty) empty = &windows[at];
    }
    if (empty && window) empty->at = window;
    return window ? empty : NULL;
}

/* The launcher's window decides the size. When the game asks for one, it's
   told the size it really has, or it draws and clicks in the wrong place. */
size_callback glfwSetWindowSizeCallback(void *window, size_callback callback)
{
    struct window *one = kept(window);
    if (one) {
        one->told = callback;
        one->tell = callback != NULL;
    }
    return REAL(size_callback (*)(void *, size_callback), "glfwSetWindowSizeCallback")(window, callback);
}

static void tell(void *window)
{
    struct window *one = kept(window);
    if (one) one->tell = 1;
}

void glfwSetWindowSize(void *window, int width, int height) { tell(window); }
void glfwSetWindowMonitor(void *window, void *monitor, int x, int y, int width, int height, int rate)
{
    tell(window);
}

void glfwPollEvents(void)
{
    REAL(void (*)(void), "glfwPollEvents")();
    for (size_t at = 0; at < sizeof windows / sizeof *windows; at++) {
        struct window one = windows[at];
        if (!one.at || !one.tell || !one.told) continue;
        int width, height;
        windows[at].tell = 0;
        REAL(void (*)(void *, int *, int *), "glfwGetWindowSize")(one.at, &width, &height);
        one.told(one.at, width, height);
    }
}

void glfwDestroyWindow(void *window)
{
    struct window *one = kept(window);
    if (one) *one = (struct window){0};
    REAL(void (*)(void *), "glfwDestroyWindow")(window);
}

void glfwTerminate(void)
{
    for (size_t at = 0; at < sizeof windows / sizeof *windows; at++) windows[at] = (struct window){0};
    REAL(void (*)(void), "glfwTerminate")();
}

/* Under X11 a key held with Ctrl or Alt types nothing. Here GLFW says what it
   would have typed and that they're held, and the game only looks at the
   first: Ctrl+A would write an "a". */
static void letter(void *window, unsigned int letter, int held)
{
    enum { CONTROL = 2, ALT = 4 };
    struct window *one = kept(window);
    if (one && one->typed && !(held & (CONTROL | ALT))) one->typed(window, letter, held);
}

letter_callback glfwSetCharModsCallback(void *window, letter_callback callback)
{
    typedef letter_callback (*set)(void *, letter_callback);
    struct window *one = kept(window);
    if (!one) return REAL(set, "glfwSetCharModsCallback")(window, callback);
    letter_callback before = one->typed;
    one->typed = callback;
    REAL(set, "glfwSetCharModsCallback")(window, callback ? letter : NULL);
    return before;
}

/* No title bar of its own: GLFW_WAYLAND_LIBDECOR, GLFW_WAYLAND_DISABLE_LIBDECOR. */
int glfwInit(void)
{
    REAL(void (*)(int, int), "glfwInitHint")(0x00053001, 0x00038002);
    return REAL(int (*)(void), "glfwInit")();
}

/* The game leaves anything in its picture's fourth byte, which a display is
   meant to ignore. Skaera reads it as how see-through the picture is, so it's
   filled in here. To be removed once Skaera can be told to ignore it. */
void glfwSwapBuffers(void *window)
{
    typedef void *(*lookup)(const char *);
    static void (*mask)(unsigned char, unsigned char, unsigned char, unsigned char);
    static void (*colour)(float, float, float, float);
    static void (*clear)(unsigned int);
    static void (*enable)(unsigned int), (*disable)(unsigned int);
    static unsigned char (*enabled)(unsigned int);
    static void (*bools)(unsigned int, unsigned char *);
    static void (*floats)(unsigned int, float *);
    static void (*ints)(unsigned int, int *);
    static void (*bind)(unsigned int, unsigned int);
    /* Only the first picture's mask, where there can be more. */
    static void (*mask_of)(unsigned int, unsigned char, unsigned char, unsigned char, unsigned char);
    static void (*bools_of)(unsigned int, unsigned int, unsigned char *);
    if (!mask) {
        lookup find = REAL(lookup, "glfwGetProcAddress");
        colour = find("glClearColor");
        clear = find("glClear");
        enable = find("glEnable");
        disable = find("glDisable");
        enabled = find("glIsEnabled");
        bools = find("glGetBooleanv");
        floats = find("glGetFloatv");
        ints = find("glGetIntegerv");
        bind = find("glBindFramebuffer");
        mask_of = find("glColorMaski");
        bools_of = find("glGetBooleani_v");
        mask = find("glColorMask");
    }
    if (mask && colour && clear && enable && disable && enabled && bools && floats && ints && bind) {
        enum { SCISSOR = 0x0C11, MASK = 0x0C23, CLEAR = 0x0C22, DRAWN_TO = 0x8CA6, DRAW = 0x8CA9, COLOUR = 0x4000 };
        unsigned char was_mask[4], was_scissor = enabled(SCISSOR);
        float was_colour[4];
        int was_drawn_to = 0;
        int alone = mask_of && bools_of;
        if (alone) bools_of(MASK, 0, was_mask);
        else bools(MASK, was_mask);
        floats(CLEAR, was_colour);
        ints(DRAWN_TO, &was_drawn_to);
        bind(DRAW, 0);
        disable(SCISSOR);
        if (alone) mask_of(0, 0, 0, 0, 1);
        else mask(0, 0, 0, 1);
        colour(0, 0, 0, 1);
        clear(COLOUR);
        if (alone) mask_of(0, was_mask[0], was_mask[1], was_mask[2], was_mask[3]);
        else mask(was_mask[0], was_mask[1], was_mask[2], was_mask[3]);
        colour(was_colour[0], was_colour[1], was_colour[2], was_colour[3]);
        if (was_scissor) enable(SCISSOR);
        bind(DRAW, (unsigned int)was_drawn_to);
    }
    REAL(void (*)(void *), "glfwSwapBuffers")(window);
}
