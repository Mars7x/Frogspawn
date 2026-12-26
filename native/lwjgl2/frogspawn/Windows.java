package frogspawn;

import java.applet.Applet;
import java.awt.*;
import java.awt.datatransfer.Clipboard;
import java.awt.datatransfer.ClipboardOwner;
import java.awt.datatransfer.DataFlavor;
import java.awt.datatransfer.StringSelection;
import java.awt.datatransfer.Transferable;
import java.awt.datatransfer.UnsupportedFlavorException;
import java.awt.dnd.DragGestureEvent;
import java.awt.dnd.InvalidDnDOperationException;
import java.awt.dnd.peer.DragSourceContextPeer;
import java.awt.event.WindowEvent;
import java.awt.font.TextAttribute;
import java.awt.im.InputMethodHighlight;
import java.awt.im.spi.InputMethodDescriptor;
import java.awt.image.BufferedImage;
import java.awt.image.ColorModel;
import java.awt.peer.*;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.net.URI;
import java.net.URL;
import java.net.URLConnection;
import java.net.URLStreamHandler;
import java.net.URLStreamHandlerFactory;
import java.util.Map;
import javax.swing.JFileChooser;
import sun.awt.LightweightFrame;
import sun.awt.SunToolkit;
import sun.awt.datatransfer.DataTransferer;

/**
 * AWT with windows that are never seen, in place of the one that needs X11. The game draws in
 * LWJGL's window; before 1.6 it only wants one of AWT's round it. Later ones use the clipboard,
 * which here is what LWJGL's window has.
 *
 * <p>Java finds this by its name, in {@code awt.toolkit}.
 */
public final class Windows extends SunToolkit {
    /** The clipboard of the window, once there is one. */
    public interface Board {
        String pasted();

        void copied(String text);
    }

    public static volatile Board board;

    /** Where the pointer is in that window, from its top. The first versions look around by it. */
    public interface Pointer {
        Point at();

        void put(int x, int y);
    }

    public static volatile Pointer pointer;

    /** Java's, which has what's on that one. */
    private final Clipboard clipboard = new Clipboard("game") {
        private void look() {
            String text = board == null ? null : board.pasted();
            if (text != null) contents = new StringSelection(text);
        }

        public synchronized Transferable getContents(Object asks) {
            look();
            return contents;
        }

        public Object getData(DataFlavor flavor) throws UnsupportedFlavorException, IOException {
            look();
            return super.getData(flavor);
        }

        public boolean isDataFlavorAvailable(DataFlavor flavor) {
            look();
            return super.isDataFlavorAvailable(flavor);
        }

        public DataFlavor[] getAvailableDataFlavors() {
            look();
            return super.getAvailableDataFlavors();
        }

        public synchronized void setContents(Transferable of, ClipboardOwner owner) {
            super.setContents(of, owner);
            try {
                Object text = of == null ? null : of.getTransferData(DataFlavor.stringFlavor);
                if (board != null && text != null) board.copied((String) text);
            } catch (UnsupportedFlavorException | IOException noText) {
                // A picture, say: it's only the game's.
            }
        }
    };
    private Window focusedWindow;
    private Component focused;

    /** The room there is as the game starts. */
    public static Dimension room() {
        String[] size = String.valueOf(System.getenv("FROGSPAWN_SIZE")).split("x");
        if (size.length != 2) return new Dimension(1280, 720);
        return new Dimension(Integer.parseInt(size[0]), Integer.parseInt(size[1]));
    }

    /** Has a game in a window of Java's close: before 1.6 they don't look at LWJGL's. */
    public static void close(Component game) {
        for (Component whole = game; whole != null; whole = whole.getParent()) {
            if (whole instanceof Applet) {
                final Applet applet = (Applet) whole;
                // It waits for the game to save, which can't be on the game's own thread.
                new Thread("Closing") {
                    public void run() {
                        applet.destroy();
                        System.exit(0);
                    }
                }.start();
                return;
            }
            if (whole instanceof Window) {
                getDefaultToolkit().getSystemEventQueue()
                        .postEvent(new WindowEvent((Window) whole, WindowEvent.WINDOW_CLOSING));
                return;
            }
        }
    }

    /** A window or part of one that does nothing but say how large it is. */
    private <P> P unseen(Class<P> kind, final Object of) {
        InvocationHandler answers = new InvocationHandler() {
            public Object invoke(Object self, Method method, Object[] given) {
                Component part = of instanceof Component ? (Component) of : null;
                switch (method.getName()) {
                    case "setVisible":
                        if (of instanceof Dialog && (Boolean) given[0]) choose((Dialog) of);
                        return null;
                    case "equals": return self == given[0];
                    case "hashCode": return System.identityHashCode(self);
                    case "toString": return "unseen " + of;
                    case "getLocationOnScreen": return new Point();
                    case "getInsets": case "insets": return new Insets(0, 0, 0, 0);
                    case "getGraphicsConfiguration": return Screen.ONE.getDefaultConfiguration();
                    case "getColorModel": return ColorModel.getRGBdefault();
                    case "getToolkit": return Windows.this;
                    case "getGraphics": return new BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB).createGraphics();
                    case "getFontMetrics": return getFontMetrics((Font) given[0]);
                    case "getMinimumSize": case "getPreferredSize": case "minimumSize": case "preferredSize":
                        return part == null ? new Dimension() : part.getSize();
                    default: return nothing(method.getReturnType());
                }
            }
        };
        return kind.cast(Proxy.newProxyInstance(Windows.class.getClassLoader(), new Class<?>[] {kind}, answers));
    }

    /**
     * Classic looks for the player's levels on a page that's long gone, and lets nobody save one till it has: it's
     * told that there are none.
     */
    static {
        if (Boolean.getBoolean("frogspawn.fixed")) {
            URL.setURLStreamHandlerFactory(new URLStreamHandlerFactory() {
                public URLStreamHandler createURLStreamHandler(String protocol) {
                    if (!protocol.equals("http")) return null;
                    return new sun.net.www.protocol.http.Handler() {
                        protected URLConnection openConnection(URL page) throws IOException {
                            return page.getPath().equals("/listmaps.jsp") ? none(page) : super.openConnection(page);
                        }
                    };
                }
            });
        }
    }

    private static URLConnection none(URL page) {
        return new URLConnection(page) {
            public void connect() {}

            public InputStream getInputStream() {
                return new ByteArrayInputStream("-;-;-;-;-".getBytes());
            }
        };
    }

    /** Classic asks where its level is to go, or is, in a window of Java's: it has the one place, in its folder. */
    private static void choose(Container within) {
        if (!Boolean.getBoolean("frogspawn.fixed")) return;
        for (Component part : within.getComponents()) {
            if (part instanceof JFileChooser) {
                JFileChooser chooser = (JFileChooser) part;
                File level = new File(System.getProperty("user.dir"), "level.mine");
                if (chooser.getDialogType() != JFileChooser.SAVE_DIALOG && !level.exists()) {
                    // Nothing was saved yet: it isn't to wait for an answer.
                    chooser.cancelSelection();
                    return;
                }
                chooser.setSelectedFile(level);
                chooser.approveSelection();
            } else if (part instanceof Container) {
                choose((Container) part);
            }
        }
    }

    private static Object nothing(Class<?> kind) {
        if (kind == boolean.class) return false;
        if (kind == int.class) return 0;
        if (kind == long.class) return 0L;
        if (kind == float.class) return 0f;
        if (kind == double.class) return 0.;
        return null;
    }

    /** Before 1.6 the game reads its size off this as it starts, and some never again. */
    public FramePeer createFrame(Frame of) {
        of.setPreferredSize(room());
        return unseen(FramePeer.class, of);
    }
    public FramePeer createLightweightFrame(LightweightFrame of) { return unseen(FramePeer.class, of); }
    public WindowPeer createWindow(Window of) { return unseen(WindowPeer.class, of); }
    public DialogPeer createDialog(Dialog of) { return unseen(DialogPeer.class, of); }
    public CanvasPeer createCanvas(Canvas of) { return unseen(CanvasPeer.class, of); }
    public PanelPeer createPanel(Panel of) { return unseen(PanelPeer.class, of); }
    public ButtonPeer createButton(Button of) { return unseen(ButtonPeer.class, of); }
    public TextFieldPeer createTextField(TextField of) { return unseen(TextFieldPeer.class, of); }
    public TextAreaPeer createTextArea(TextArea of) { return unseen(TextAreaPeer.class, of); }
    public ChoicePeer createChoice(Choice of) { return unseen(ChoicePeer.class, of); }
    public LabelPeer createLabel(Label of) { return unseen(LabelPeer.class, of); }
    public ListPeer createList(List of) { return unseen(ListPeer.class, of); }
    public CheckboxPeer createCheckbox(Checkbox of) { return unseen(CheckboxPeer.class, of); }
    public ScrollbarPeer createScrollbar(Scrollbar of) { return unseen(ScrollbarPeer.class, of); }
    public ScrollPanePeer createScrollPane(ScrollPane of) { return unseen(ScrollPanePeer.class, of); }
    public FileDialogPeer createFileDialog(FileDialog of) { return unseen(FileDialogPeer.class, of); }
    public MenuBarPeer createMenuBar(MenuBar of) { return unseen(MenuBarPeer.class, of); }
    public MenuPeer createMenu(Menu of) { return unseen(MenuPeer.class, of); }
    public PopupMenuPeer createPopupMenu(PopupMenu of) { return unseen(PopupMenuPeer.class, of); }
    public MenuItemPeer createMenuItem(MenuItem of) { return unseen(MenuItemPeer.class, of); }
    public CheckboxMenuItemPeer createCheckboxMenuItem(CheckboxMenuItem of) {
        return unseen(CheckboxMenuItemPeer.class, of);
    }

    public Clipboard getSystemClipboard() {
        return clipboard;
    }

    public KeyboardFocusManagerPeer getKeyboardFocusManagerPeer() {
        return new KeyboardFocusManagerPeer() {
            public void setCurrentFocusedWindow(Window window) { focusedWindow = window; }
            public Window getCurrentFocusedWindow() { return focusedWindow; }
            public void setCurrentFocusOwner(Component owner) { focused = owner; }
            public Component getCurrentFocusOwner() { return focused; }
            public void clearGlobalFocusOwner(Window window) {}
        };
    }

    protected int getScreenWidth() { return Screen.WIDTH; }
    protected int getScreenHeight() { return Screen.HEIGHT; }
    public int getScreenResolution() { return 96; }
    public ColorModel getColorModel() { return ColorModel.getRGBdefault(); }
    public FontPeer getFontPeer(String name, int style) { return null; }
    public void beep() {}
    public void sync() {}
    protected boolean syncNativeQueue(long wait) { return false; }
    public void grab(Window window) {}
    public void ungrab(Window window) {}
    public Map<TextAttribute, ?> mapInputMethodHighlight(InputMethodHighlight highlight) { return null; }
    public InputMethodDescriptor getInputMethodAdapterDescriptor() { return null; }

    /** Java's own asks itself without end. */
    public boolean areExtraMouseButtonsEnabled() { return true; }

    // Links and folders, which the desktop opens.

    public boolean isDesktopSupported() { return true; }

    protected DesktopPeer createDesktopPeer(Desktop of) {
        return new DesktopPeer() {
            public boolean isSupported(Desktop.Action what) {
                return what == Desktop.Action.BROWSE || what == Desktop.Action.OPEN;
            }

            public void browse(URI link) throws IOException { show(link.toString()); }
            public void open(File file) throws IOException { show(file.toURI().toString()); }
            public void mail(URI link) throws IOException { show(link.toString()); }
            public void edit(File file) throws IOException { throw new IOException("Can't edit"); }
            public void print(File file) throws IOException { throw new IOException("Can't print"); }
            public void mail() throws IOException { throw new IOException("Can't mail"); }
        };
    }

    /** Has the desktop open a link: it asks which program to, where it likes. */
    public static void show(String link) throws IOException {
        if (link.startsWith("-")) throw new IOException("Not a link");
        ProcessBuilder opens = new ProcessBuilder("xdg-open", link).inheritIO();
        // Those are the game's.
        opens.environment().remove("LD_PRELOAD");
        opens.environment().remove("LD_LIBRARY_PATH");
        opens.start();
    }

    // What there isn't.

    public boolean isTraySupported() { return false; }
    public boolean isModalityTypeSupported(Dialog.ModalityType kind) { return false; }
    public boolean isModalExclusionTypeSupported(Dialog.ModalExclusionType kind) { return false; }
    public DataTransferer getDataTransferer() { return null; }
    public PrintJob getPrintJob(Frame of, String title, java.util.Properties how) { return null; }

    public DragSourceContextPeer createDragSourceContextPeer(DragGestureEvent of) {
        throw new InvalidDnDOperationException();
    }

    public TrayIconPeer createTrayIcon(TrayIcon of) { throw new HeadlessException(); }
    public SystemTrayPeer createSystemTray(SystemTray of) { throw new HeadlessException(); }

    public RobotPeer createRobot(Robot of, GraphicsDevice screen) throws AWTException {
        return new RobotPeer() {
            public void mouseMove(int x, int y) {
                if (pointer != null) pointer.put(x, y);
            }

            public void mousePress(int buttons) {}
            public void mouseRelease(int buttons) {}
            public void mouseWheel(int amount) {}
            public void keyPress(int key) {}
            public void keyRelease(int key) {}
            public int getRGBPixel(int x, int y) { return 0; }
            public int[] getRGBPixels(Rectangle bounds) { return new int[bounds.width * bounds.height]; }
            public void dispose() {}
        };
    }

    protected MouseInfoPeer getMouseInfoPeer() {
        return new MouseInfoPeer() {
            public int fillPointWithCoords(Point into) {
                if (pointer != null) into.setLocation(pointer.at());
                return 0;
            }

            public boolean isWindowUnderMouse(Window window) { return true; }
        };
    }
}
