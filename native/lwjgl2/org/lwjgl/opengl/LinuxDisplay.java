package org.lwjgl.opengl;

import frogspawn.Windows;
import java.awt.Canvas;
import java.awt.Component;
import java.awt.Dimension;
import java.awt.Point;
import java.awt.Window;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.nio.ByteBuffer;
import java.nio.FloatBuffer;
import java.nio.IntBuffer;
import org.lwjgl.LWJGLException;
import org.lwjgl.input.Keyboard;
import org.lwjgl.input.Mouse;

/**
 * LWJGL 2's window, keyboard and mouse, on Wayland instead of X11. Frogspawn's window decides the
 * size and whether the screen is filled, so the game is only told of them.
 *
 * <p>The native half is crates/frogspawn-lwjgl/src/window.rs.
 */
final class LinuxDisplay implements DisplayImplementation {
    static long window;

    static native void nInit() throws LWJGLException;
    static native long nWindow(int width, int height, String title);
    static native long nShared(long other);
    static native void nDestroy(long window);
    static native void nSwap(long window);
    static native void nCurrent(long window);
    static native boolean nIsCurrent(long window);
    static native void nInterval(int pictures);
    static native void nTitle(long window, String title);
    static native void nGrab(long window, boolean held);
    /** The width, above the height. */
    static native long nSize(long window);
    /** Draws the picture as large as the window has room for. Returns its size, as nSize does, or 0. */
    static native long nFit(long window);
    /** What's on the clipboard, or null, and what's to be on it. */
    static native String nPasted();
    static native void nCopied(String text);
    /** Fills with what happened since the last time, four numbers each. Returns how many. */
    static native int nPoll(long[] into);

    /** What happened, by the numbers window.rs gives. */
    private static final int SIZED = 1, FOCUSED = 2, CLOSED = 3, KEY = 4, LETTER = 5, MOVED = 6, BUTTON = 7,
            SCROLLED = 8, ENTERED = 9;
    private static final int RELEASED = 0, REPEATED = 2, HELD_CONTROL = 2;
    /** What GLFW says for one step of a wheel. */
    private static final double STEP = 1.5;
    /** How many times a new size is told: a game that's still loading isn't listening. */
    private static final int TOLD = 90;

    private final long[] happened = new long[4 * 1024];
    private String title = "Minecraft";
    private Canvas parent;
    private int width, height, resized;
    /** The size of a game that never asks for another, or 0. */
    private static int fixedWidth, fixedHeight;

    /** Before a picture is shown. */
    static void fit() {
        long size = fixedWidth == 0 ? 0 : nFit(window);
        if (size == 0) return;
        fixedWidth = (int) (size >> 32);
        fixedHeight = (int) size;
    }
    private boolean focused, inside, close, dirty;

    private EventQueue keys = new EventQueue(Keyboard.EVENT_SIZE), mice = new EventQueue(Mouse.EVENT_SIZE);
    private final ByteBuffer key = ByteBuffer.allocate(Keyboard.EVENT_SIZE);
    private final ByteBuffer mouse = ByteBuffer.allocate(Mouse.EVENT_SIZE);
    private final byte[] down = new byte[Keyboard.KEYBOARD_SIZE], buttons = new byte[8];

    /** Where the pointer is, how far it went since it was asked, and the rest of a step. */
    private int x, y, wentX, wentY, wheel;
    private double lastX, lastY, restX, restY, restWheel;
    /** How far it went, or that it's elsewhere, not told yet, and when. */
    private int toldX, toldY;
    private boolean moves;
    private long movedAt;
    private boolean grabbed, known;
    /** A pointer that isn't seen, and whether the game has it. */
    private static final Object EMPTY = new Object();
    private boolean hidden;

    /** A key that's waiting for the letter it types, so that both arrive as one. */
    private int pressed = -1, letter;
    private boolean repeated;
    private long pressedAt;

    // The window.

    public DisplayMode init() throws LWJGLException {
        nInit();
        Dimension room = Windows.room();
        return new DisplayMode(room.width, room.height, 32, 60);
    }

    public void createWindow(DrawableLWJGL drawable, DisplayMode mode, Canvas parent, int atX, int atY)
            throws LWJGLException {
        this.parent = parent;
        // The first versions draw in what's there from the start.
        Dimension room = Windows.room();
        if (window == 0) window = nWindow(room.width, room.height, title);
        if (window == 0) throw new LWJGLException("Could not create the window");
        final Thread players = Thread.currentThread();
        Windows.board = new Windows.Board() {
            // GLFW takes these only from the thread its window is on.
            public String pasted() {
                return Thread.currentThread() == players ? nPasted() : null;
            }

            public void copied(String text) {
                if (Thread.currentThread() == players) nCopied(text);
            }
        };
        Windows.pointer = new Windows.Pointer() {
            public Point at() {
                return new Point(x, getHeight() - 1 - y);
            }

            public void put(int toX, int toY) {
                setCursorPosition(toX, getHeight() - 1 - toY);
            }
        };
        long size = nSize(window);
        sized((int) (size >> 32), (int) size);
        tell("current_mode", new DisplayMode(width, height, 32, 60));
        if (Boolean.getBoolean("frogspawn.fixed")) {
            fixedWidth = width;
            fixedHeight = height;
        }
        close = false;
    }

    /** It stays: filling the screen, a game does away with it and makes another, and what it drew with is its. */
    public void destroyWindow() {}

    private void sized(int width, int height) {
        this.width = width;
        this.height = height;
        if (fixedWidth != 0) return;
        resized = TOLD;
        dirty = true;
        tell("initial_mode", new DisplayMode(width, height, 32, 60));
        // Before 1.6 the game goes by the size of its place in a window of Java's.
        Component whole = parent;
        while (whole != null && !(whole instanceof Window) && whole.getParent() != null) whole = whole.getParent();
        if (whole != null && whole != parent) {
            whole.setSize(width, height);
            whole.validate();
        }
        if (parent != null) parent.setSize(width, height);
    }

    /** Sets something LWJGL's own Display keeps to itself. */
    private static void tell(String name, Object value) {
        try {
            Field field = Display.class.getDeclaredField(name);
            field.setAccessible(true);
            Field modifiers = Field.class.getDeclaredField("modifiers");
            modifiers.setAccessible(true);
            modifiers.setInt(field, field.getModifiers() & ~Modifier.FINAL);
            field.set(null, value);
        } catch (ReflectiveOperationException e) {
            System.err.println("Display." + name + ": " + e);
        }
    }

    /** The game fills Frogspawn's window as it is: were it told it's full screen, it'd miss new sizes. */
    public void switchDisplayMode(DisplayMode mode) {
        tell("fullscreen", false);
        resized = TOLD;
    }

    public void resetDisplayMode() {}

    public DisplayMode[] getAvailableDisplayModes() {
        return new DisplayMode[] {new DisplayMode(width > 0 ? width : 1280, height > 0 ? height : 720, 32, 60)};
    }

    public boolean wasResized() {
        if (resized > 0) resized--;
        return resized > 0;
    }

    public void setTitle(String title) {
        this.title = title;
        if (window != 0) nTitle(window, title);
    }

    public boolean isCloseRequested() {
        boolean was = close;
        close = false;
        return was;
    }

    public boolean isDirty() {
        boolean was = dirty;
        dirty = false;
        return was;
    }

    public boolean isVisible() {
        return true;
    }

    public boolean isActive() {
        return focused;
    }

    public boolean isInsideWindow() {
        return inside;
    }

    public int getWidth() {
        return fixedWidth != 0 ? fixedWidth : width;
    }

    public int getHeight() {
        return fixedHeight != 0 ? fixedHeight : height;
    }

    public int getX() {
        return 0;
    }

    public int getY() {
        return 0;
    }

    public float getPixelScaleFactor() {
        return 1f;
    }

    public PeerInfo createPeerInfo(PixelFormat format, ContextAttribs attributes) {
        return new PeerInfo(ByteBuffer.allocateDirect(8)) {
            protected void doLockAndInitHandle() {}

            protected void doUnlock() {}
        };
    }

    // What the game isn't given.

    public void reshape(int x, int y, int width, int height) {}

    public void setResizable(boolean resizable) {}

    public int setIcon(ByteBuffer[] icons) {
        return 0;
    }

    public int getGammaRampLength() {
        return 0;
    }

    public void setGammaRamp(FloatBuffer ramp) {}

    public String getAdapter() {
        return null;
    }

    public String getVersion() {
        return null;
    }

    public int getPbufferCapabilities() {
        return 0;
    }

    public boolean isBufferLost(PeerInfo peer) {
        return false;
    }

    public PeerInfo createPbuffer(
            int width, int height, PixelFormat format, ContextAttribs attributes, IntBuffer list, IntBuffer made)
            throws LWJGLException {
        throw new LWJGLException("No pbuffers");
    }

    public void setPbufferAttrib(PeerInfo peer, int attribute, int value) {}

    public void bindTexImageToPbuffer(PeerInfo peer, int buffer) {}

    public void releaseTexImageFromPbuffer(PeerInfo peer, int buffer) {}

    // What happens in it.

    public void update() {
        int count;
        do {
            count = nPoll(happened);
            for (int i = 0; i < count; i++)
                happened((int) happened[i * 4], happened[i * 4 + 1], happened[i * 4 + 2], happened[i * 4 + 3]);
        } while (count == happened.length / 4);
        went();
        typed();
    }

    private void happened(int what, long a, long b, long c) {
        long now = System.nanoTime();
        switch (what) {
            case SIZED:
                sized((int) a, (int) b);
                break;
            case FOCUSED:
                focused = a != 0;
                if (!focused) letGo(now);
                break;
            case CLOSED:
                close = true;
                Windows.close(parent);
                break;
            case KEY:
                key(keycode((int) a), (int) b, (c & HELD_CONTROL) != 0, now);
                break;
            case LETTER:
                if (pressed >= 0) {
                    letter = (int) a;
                    typed();
                } else {
                    put(0, 1, (int) a, now, false);
                }
                break;
            case MOVED:
                moved(Double.longBitsToDouble(a), Double.longBitsToDouble(b), now);
                break;
            case BUTTON:
                if (a < buttons.length) {
                    buttons[(int) a] = (byte) b;
                    clicked((int) a, (int) b, 0, now);
                }
                break;
            case SCROLLED:
                scrolled(Double.longBitsToDouble(b) / STEP * 120, now);
                break;
            case ENTERED:
                inside = a != 0;
                break;
            default:
        }
    }

    // The keyboard.

    private void key(int code, int action, boolean control, long now) {
        typed();
        // As the window is left, all of them are let go at once, and then each again.
        if (code == 0 || action == RELEASED && down[code] == 0) return;
        down[code] = (byte) (action == RELEASED ? 0 : 1);
        if (action == RELEASED) {
            put(code, 0, 0, now, false);
            return;
        }
        pressed = code;
        repeated = action == REPEATED;
        pressedAt = now;
        letter = unprinted(code, control);
        if (letter != 0) typed();
    }

    private void typed() {
        if (pressed < 0) return;
        put(pressed, 1, letter, pressedAt, repeated);
        pressed = -1;
        letter = 0;
    }

    private void letGo(long now) {
        typed();
        for (int code = 0; code < down.length; code++) {
            if (down[code] == 0) continue;
            down[code] = 0;
            put(code, 0, 0, now, false);
        }
    }

    private void put(int code, int state, int letter, long now, boolean repeated) {
        key.clear();
        key.putInt(code).put((byte) state).putInt(letter).putLong(now).put((byte) (repeated ? 1 : 0));
        key.flip();
        keys.putEvent(key);
    }

    /** The letters of keys that type none, and of those held with Ctrl, which X11 used to give. */
    private static int unprinted(int code, boolean control) {
        switch (code) {
            case Keyboard.KEY_RETURN:
            case Keyboard.KEY_NUMPADENTER:
                return '\r';
            case Keyboard.KEY_BACK:
                return '\b';
            case Keyboard.KEY_TAB:
                return '\t';
            case Keyboard.KEY_ESCAPE:
                return 27;
            case Keyboard.KEY_DELETE:
                return 127;
            default:
        }
        String name = control ? Keyboard.getKeyName(code) : null;
        boolean isLetter = name != null && name.length() == 1 && name.charAt(0) >= 'A' && name.charAt(0) <= 'Z';
        return isLetter ? name.charAt(0) - 'A' + 1 : 0;
    }

    /** LWJGL's number for a key of Linux's. They're the same up to F12. */
    private static int keycode(int key) {
        if (key > 0 && key <= 88) return key;
        switch (key) {
            case 96: return Keyboard.KEY_NUMPADENTER;
            case 97: return Keyboard.KEY_RCONTROL;
            case 98: return Keyboard.KEY_DIVIDE;
            case 99: return Keyboard.KEY_SYSRQ;
            case 100: return Keyboard.KEY_RMENU;
            case 102: return Keyboard.KEY_HOME;
            case 103: return Keyboard.KEY_UP;
            case 104: return Keyboard.KEY_PRIOR;
            case 105: return Keyboard.KEY_LEFT;
            case 106: return Keyboard.KEY_RIGHT;
            case 107: return Keyboard.KEY_END;
            case 108: return Keyboard.KEY_DOWN;
            case 109: return Keyboard.KEY_NEXT;
            case 110: return Keyboard.KEY_INSERT;
            case 111: return Keyboard.KEY_DELETE;
            case 117: return Keyboard.KEY_NUMPADEQUALS;
            case 119: return Keyboard.KEY_PAUSE;
            case 125: return Keyboard.KEY_LMETA;
            case 126: return Keyboard.KEY_RMETA;
            case 127: return Keyboard.KEY_APPS;
            case 183: return Keyboard.KEY_F13;
            case 184: return Keyboard.KEY_F14;
            case 185: return Keyboard.KEY_F15;
            default: return 0;
        }
    }

    public void createKeyboard() {
        keys = new EventQueue(Keyboard.EVENT_SIZE);
    }

    public void destroyKeyboard() {}

    public void pollKeyboard(ByteBuffer into) {
        int at = into.position();
        into.put(down);
        into.position(at);
    }

    public void readKeyboard(ByteBuffer into) {
        keys.copyEvents(into);
    }

    // The mouse. LWJGL counts from the bottom, and tells how far it went while the game holds it.

    private void moved(double toX, double toY, long now) {
        int width = this.width, height = this.height;
        if (fixedWidth != 0) {
            // As nFit has it.
            double scale = Math.min((double) width / fixedWidth, (double) height / fixedHeight);
            toX = (toX - (width - fixedWidth * scale) / 2) / scale;
            toY = (toY - (height - fixedHeight * scale) / 2) / scale;
            width = fixedWidth;
            height = fixedHeight;
        }
        if (!known) {
            known = true;
            lastX = toX;
            lastY = toY;
        }
        restX += toX - lastX;
        restY += lastY - toY;
        lastX = toX;
        lastY = toY;
        int right = (int) restX, up = (int) restY;
        restX -= right;
        restY -= up;
        if (hidden && !grabbed) {
            x += right;
            y += up;
            moves = moves || right != 0 || up != 0;
        } else if (!grabbed) {
            x = Math.max(0, Math.min(width - 1, (int) toX));
            y = Math.max(0, Math.min(height - 1, height - 1 - (int) toY));
            moves = true;
        } else if (right != 0 || up != 0) {
            wentX += right;
            wentY += up;
            toldX += right;
            toldY += up;
            moves = true;
        }
        movedAt = now;
    }

    /** All of its way at once: LWJGL has room for 200, and a mouse can tell of 8000 a second. */
    private void went() {
        if (!moves) return;
        mouse(-1, 0, grabbed ? toldX : x, grabbed ? toldY : y, 0, movedAt);
        moves = false;
        toldX = toldY = 0;
    }

    private void clicked(int button, int state, int steps, long now) {
        went();
        mouse(button, state, grabbed ? 0 : x, grabbed ? 0 : y, steps, now);
    }

    /** Only whole steps, one at a time: games go to the next place for each, however far it says it went. */
    private void scrolled(double by, long now) {
        if (by * restWheel < 0) restWheel = 0;
        restWheel += by;
        int step = restWheel < 0 ? -120 : 120;
        while (Math.abs(restWheel) > 119.5) {
            restWheel -= step;
            wheel += step;
            clicked(-1, 0, step, now);
        }
    }

    private void mouse(int button, int state, int a, int b, int steps, long now) {
        mouse.clear();
        mouse.put((byte) button).put((byte) state).putInt(a).putInt(b).putInt(steps).putLong(now);
        mouse.flip();
        mice.putEvent(mouse);
    }

    public void createMouse() {
        mice = new EventQueue(Mouse.EVENT_SIZE);
    }

    public void destroyMouse() {}

    public void pollMouse(IntBuffer at, ByteBuffer held) {
        at.put(0, grabbed ? wentX : x).put(1, grabbed ? wentY : y).put(2, wheel);
        wentX = wentY = wheel = 0;
        for (int i = 0; i < buttons.length; i++) held.put(i, buttons[i]);
    }

    public void readMouse(ByteBuffer into) {
        mice.copyEvents(into);
    }

    public void grabMouse(boolean grab) {
        if (grab == grabbed) return;
        grabbed = grab;
        nGrab(window, grab || hidden);
        known = false;
        restX = restY = 0;
        wentX = wentY = 0;
        toldX = toldY = 0;
        moves = false;
        mice = new EventQueue(Mouse.EVENT_SIZE);
    }

    public void setCursorPosition(int x, int y) {
        this.x = x;
        this.y = y;
    }

    public boolean hasWheel() {
        return true;
    }

    public int getButtonCount() {
        return buttons.length;
    }

    /** Only versions before alpha are given one: they look around by hiding the pointer behind an empty one and
     * putting it back in the middle each time. The window holds it meanwhile, as it does when it's grabbed. */
    public void setNativeCursor(Object cursor) {
        boolean hide = cursor == EMPTY;
        if (hide == hidden) return;
        hidden = hide;
        nGrab(window, grabbed || hide);
        known = false;
        restX = restY = 0;
    }

    /** That a pixel can be left out. */
    public int getNativeCursorCapabilities() {
        return Boolean.getBoolean("frogspawn.pointer") ? 1 : 0;
    }

    public int getMinCursorSize() {
        return 1;
    }

    public int getMaxCursorSize() {
        return 64;
    }

    public Object createCursor(int width, int height, int x, int y, int count, IntBuffer pictures, IntBuffer waits) {
        for (int at = pictures.position(); at < pictures.limit(); at++) {
            if (pictures.get(at) >>> 24 != 0) return new Object();
        }
        return EMPTY;
    }

    public void destroyCursor(Object cursor) {}
}
