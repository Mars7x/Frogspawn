package frogspawn;

import java.io.File;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.util.Arrays;

/**
 * Starts the game with the words in a file that only the player can read.
 * Everyone who uses the computer can see those a program is started with, and
 * the player's pass is one of them. Java 9 and later read such a file
 * themselves.
 *
 * The file has the game's own first class and then its words, each ended by a
 * zero.
 */
public final class Start {
    public static void main(String[] file) throws Throwable {
        // Read as Java reads the words it's started with.
        String all = new String(Files.readAllBytes(new File(file[0]).toPath()),
                System.getProperty("sun.jnu.encoding"));
        String[] words = all.split("\0", -1);
        String[] args = Arrays.copyOfRange(words, 1, words.length - 1);
        Class<?> game = Class.forName(words[0], true, ClassLoader.getSystemClassLoader());
        Method main = game.getMethod("main", String[].class);
        main.setAccessible(true);
        try {
            main.invoke(null, (Object) args);
        } catch (InvocationTargetException error) {
            throw error.getCause();
        }
    }
}
