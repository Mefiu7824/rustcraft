package com.rustcraft.game;

import android.view.Surface;

/**
 * JNI bindings for the RustCraft native game engine.
 */
public class RustCraftNative {
    static {
        System.loadLibrary("rustcraft");
    }

    /**
     * Initializes the RustCraft game engine state machine.
     */
    public static native boolean nativeInit(int width, int height, int seed, String internalFilesDir);

    /**
     * Binds or unbinds an Android Surface to ANativeWindow without changing dimensions.
     */
    public static native void nativeSetSurface(Surface surface);

    /**
     * Binds an Android Surface and synchronizes the internal 540p render aspect ratio to the physical surface size.
     */
    public static native void nativeSurfaceChanged(Surface surface, int width, int height);

    /**
     * Advances game simulation and renders a frame directly to ANativeWindow.
     *
     * @param dt Delta time in seconds (or 0.0 to auto-measure).
     * @return Status bitmask:
     *   Bit 0 (1)  = Soft keyboard requested
     *   Bit 1 (2)  = In menu / chat state
     *   Bit 2 (4)  = Software rasterizer fallback active
     *   Bit 3 (8)  = Quit game requested
     *   Bit 4 (16) = Light UI / virtual button haptic tick
     *   Bit 5 (32) = Gameplay rumble pulse
     */
    public static native int nativeStep(float dt);

    /**
     * Dispatches touch down, move, cancel, or up events to the multi-touch virtual controls system.
     */
    public static native void nativeTouchEvent(int action, int pointerId, float x, float y, float screenW, float screenH);

    /**
     * Notifies native engine that the user dismissed the software keyboard via Back or system UI.
     */
    public static native void nativeOnKeyboardDismissed();

    /**
     * Dispatches physical gamepad analog sticks, triggers, and D-pad axes.
     */
    public static native void nativeAxisEvent(float axisX, float axisY, float axisZ, float axisRz, float axisLt, float axisRt, float axisHatX, float axisHatY);

    /**
     * Dispatches typed text from Android software keyboard / IME into the active text prompt.
     */
    public static native void nativeTextInput(String text);

    /**
     * Checks if text input is currently requesting soft keyboard visibility.
     */
    public static native boolean nativeIsTextInputActive();

    /**
     * Dispatches hardware keyboard or gamepad button events.
     */
    public static native void nativeKeyEvent(int keyCode, boolean isDown);

    /**
     * Autosaves world data when activity is paused or sent to background.
     */
    public static native void nativeSaveAndPause();

    /**
     * Cleans up native engine resources and saves world.
     */
    public static native void nativeDestroy();

    /**
     * Returns the active renderer backend name ("opengl", "vulkan", "android_software", etc.).
     */
    public static native String nativeGetRendererBackend();

    /**
     * Checks if the active renderer is hardware-accelerated (OpenGL / Vulkan).
     */
    public static native boolean nativeIsHardwareAccelerated();
}
