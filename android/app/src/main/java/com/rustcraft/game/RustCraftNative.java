package com.rustcraft.game;

import android.util.Log;
import android.view.Surface;

import java.io.File;

/**
 * JNI bindings and dynamic library loader for the RustCraft native game engine.
 * Defers loading `librustcraft.so` until `RustCraftUpdater` finishes checking for OTA patches.
 */
public class RustCraftNative {
    private static final String TAG = "RustCraftNative";
    public static final String APK_LIBRARY_SOURCE = "apk:rustcraft";

    private static volatile boolean loaded = false;
    private static volatile String loadedSource = "";

    public static boolean isLoaded() {
        return loaded;
    }

    public static String getLoadedSource() {
        return loadedSource;
    }

    /**
     * Resolves the identifier (`apk:rustcraft` or absolute `.so` path) for a candidate patch file.
     */
    public static String describeSource(File patchedSoFile) {
        if (patchedSoFile != null && patchedSoFile.isFile() && patchedSoFile.length() > 0) {
            return patchedSoFile.getAbsolutePath();
        }
        return APK_LIBRARY_SOURCE;
    }

    /**
     * Loads either the OTA-patched `librustcraft_<sha>.so` from `codeCacheDir` (read-only W^X safe)
     * or falls back to the base APK's `lib/arm64-v8a/librustcraft.so`.
     */
    public static synchronized void loadEngine(File patchedSoFile) {
        if (loaded) {
            return;
        }
        if (patchedSoFile != null && patchedSoFile.isFile() && patchedSoFile.length() > 0) {
            try {
                // Android 14+ (API 34) Safer Dynamic Code Loading requires read-only permissions.
                patchedSoFile.setWritable(false, false);
                patchedSoFile.setReadOnly();
                String absPath = patchedSoFile.getAbsolutePath();
                System.load(absPath);
                loaded = true;
                loadedSource = absPath;
                Log.i(TAG, "Loaded OTA-patched native engine: " + absPath);
                return;
            } catch (Throwable t) {
                Log.e(TAG, "Failed loading OTA-patched .so, reverting to bundled APK library", t);
                try {
                    patchedSoFile.setWritable(true, true);
                    patchedSoFile.delete();
                } catch (Throwable ignored) {}
            }
        }

        System.loadLibrary("rustcraft");
        loaded = true;
        loadedSource = APK_LIBRARY_SOURCE;
        Log.i(TAG, "Loaded bundled APK native engine (librustcraft.so)");
    }

    public static native boolean nativeInit(int width, int height, int seed, String internalFilesDir);

    public static native void nativeSetSurface(Surface surface);

    public static native void nativeSurfaceChanged(Surface surface, int width, int height);

    public static native int nativeStep(float dt);

    public static native void nativeTouchEvent(int action, int pointerId, float x, float y, float screenW, float screenH);

    public static native void nativeOnKeyboardDismissed();

    public static native void nativeAxisEvent(float axisX, float axisY, float axisZ, float axisRz, float axisLt, float axisRt, float axisHatX, float axisHatY);

    public static native void nativeGamepadConnected(boolean connected);

    public static native void nativeGamepadKeyEvent(int keyCode, boolean isDown);

    public static void safeGamepadConnected(boolean connected) {
        try {
            nativeGamepadConnected(connected);
        } catch (UnsatisfiedLinkError ignored) {}
    }

    public static void safeGamepadKeyEvent(int keyCode, boolean isDown) {
        try {
            nativeGamepadKeyEvent(keyCode, isDown);
        } catch (UnsatisfiedLinkError e) {
            nativeKeyEvent(keyCode, isDown);
        }
    }

    public static final int MOUSE_EVENT_RELATIVE = 0;
    public static final int MOUSE_EVENT_ABSOLUTE = 1;
    public static final int MOUSE_EVENT_SCROLL = 2;
    public static final int MOUSE_EVENT_HOVER_EXIT = 3;

    public static native void nativeTextInput(String text);

    public static native boolean nativeIsTextInputActive();

    public static native void nativeKeyEvent(int keyCode, boolean isDown);

    public static native void nativePhysicalInputEvent();

    public static native void nativeMouseEvent(
            int eventType,
            float xOrDx,
            float yOrDy,
            float screenW,
            float screenH,
            int buttonsMask,
            float scrollY
    );

    public static native void nativePointerCaptureChanged(boolean captured);

    public static native void nativeInputDevicesConnected(boolean hasMouse, boolean hasKeyboard);

    public static void safeMouseEvent(
            int eventType,
            float xOrDx,
            float yOrDy,
            float screenW,
            float screenH,
            int buttonsMask,
            float scrollY
    ) {
        try {
            nativeMouseEvent(eventType, xOrDx, yOrDy, screenW, screenH, buttonsMask, scrollY);
        } catch (UnsatisfiedLinkError e) {
            if (eventType != MOUSE_EVENT_HOVER_EXIT) {
                nativePhysicalInputEvent();
            }
        }
    }

    public static void safePointerCaptureChanged(boolean captured) {
        try {
            nativePointerCaptureChanged(captured);
        } catch (UnsatisfiedLinkError ignored) {}
    }

    public static void safeInputDevicesConnected(boolean hasMouse, boolean hasKeyboard) {
        try {
            nativeInputDevicesConnected(hasMouse, hasKeyboard);
        } catch (UnsatisfiedLinkError ignored) {}
    }

    public static native void nativeSaveAndPause();

    public static native void nativeResume();

    public static native void nativeDestroy();

    public static native String nativeGetRendererBackend();

    public static native boolean nativeIsHardwareAccelerated();
}
