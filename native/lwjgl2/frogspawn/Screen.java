package frogspawn;

import java.awt.Color;
import java.awt.Font;
import java.awt.Graphics2D;
import java.awt.GraphicsConfiguration;
import java.awt.GraphicsDevice;
import java.awt.GraphicsEnvironment;
import java.awt.Rectangle;
import java.awt.Transparency;
import java.awt.geom.AffineTransform;
import java.awt.image.BufferedImage;
import java.awt.image.ColorModel;
import java.awt.image.DirectColorModel;
import java.util.Locale;
import sun.java2d.SunGraphics2D;
import sun.java2d.SurfaceData;

/** The one screen {@link Windows} are on. Java finds this by its name, in {@code java.awt.graphicsenv}. */
public final class Screen extends GraphicsEnvironment {
    static final int WIDTH = 1920, HEIGHT = 1080;

    static final GraphicsDevice ONE = new GraphicsDevice() {
        private final GraphicsConfiguration configuration = new GraphicsConfiguration() {
            public GraphicsDevice getDevice() { return ONE; }
            public Rectangle getBounds() { return new Rectangle(WIDTH, HEIGHT); }
            public AffineTransform getDefaultTransform() { return new AffineTransform(); }
            public AffineTransform getNormalizingTransform() { return new AffineTransform(); }
            public ColorModel getColorModel() { return new DirectColorModel(24, 0xff0000, 0xff00, 0xff); }
            public ColorModel getColorModel(int transparency) {
                return transparency == Transparency.OPAQUE ? getColorModel() : ColorModel.getRGBdefault();
            }
        };

        public int getType() { return TYPE_RASTER_SCREEN; }
        public String getIDstring() { return "game"; }
        public GraphicsConfiguration getDefaultConfiguration() { return configuration; }
        public GraphicsConfiguration[] getConfigurations() { return new GraphicsConfiguration[] {configuration}; }
    };

    public GraphicsDevice getDefaultScreenDevice() { return ONE; }
    public GraphicsDevice[] getScreenDevices() { return new GraphicsDevice[] {ONE}; }

    public Graphics2D createGraphics(BufferedImage image) {
        SurfaceData surface = SurfaceData.getPrimarySurfaceData(image);
        return new SunGraphics2D(surface, Color.WHITE, Color.BLACK, new Font(Font.DIALOG, Font.PLAIN, 12));
    }

    // The game has letters of its own.
    public Font[] getAllFonts() { return new Font[0]; }
    public String[] getAvailableFontFamilyNames() { return new String[0]; }
    public String[] getAvailableFontFamilyNames(Locale locale) { return new String[0]; }
}
