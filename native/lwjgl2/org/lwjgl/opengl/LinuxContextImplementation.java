package org.lwjgl.opengl;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.IntBuffer;
import org.lwjgl.LWJGLException;

/** With GLFW a context belongs to a window: a shared one gets a hidden window of its own. */
final class LinuxContextImplementation implements ContextImplementation {
    private static ByteBuffer handle(long window) {
        ByteBuffer handle = ByteBuffer.allocateDirect(8).order(ByteOrder.nativeOrder());
        handle.putLong(0, window);
        return handle;
    }

    public ByteBuffer create(PeerInfo peer, IntBuffer attributes, ByteBuffer shared) throws LWJGLException {
        long window = shared == null ? LinuxDisplay.window : LinuxDisplay.nShared(shared.getLong(0));
        if (window == 0) throw new LWJGLException("Could not create context");
        return handle(window);
    }

    public void swapBuffers() throws LWJGLException {
        LinuxDisplay.fit();
        LinuxDisplay.nSwap(ContextGL.getCurrentContext().getHandle().getLong(0));
    }

    public void releaseDrawable(ByteBuffer handle) {}

    public void releaseCurrentContext() {
        LinuxDisplay.nCurrent(0);
    }

    public void update(ByteBuffer handle) {}

    public void makeCurrent(PeerInfo peer, ByteBuffer handle) {
        LinuxDisplay.nCurrent(handle.getLong(0));
    }

    public boolean isCurrent(ByteBuffer handle) {
        return LinuxDisplay.nIsCurrent(handle.getLong(0));
    }

    public void setSwapInterval(int pictures) {
        LinuxDisplay.nInterval(pictures);
    }

    public void destroy(PeerInfo peer, ByteBuffer handle) {
        if (handle.getLong(0) != LinuxDisplay.window) LinuxDisplay.nDestroy(handle.getLong(0));
    }
}
