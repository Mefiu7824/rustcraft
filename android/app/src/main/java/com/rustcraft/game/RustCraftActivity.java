package com.rustcraft.game;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.pm.ActivityInfo;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.text.InputType;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.HapticFeedbackConstants;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.Toast;

import java.io.File;
import java.util.ArrayList;
import java.util.List;

/**
 * Main Android Activity hosting the RustCraft native engine.
 * Provides fullscreen immersive layout, gesture-exclusion zones, surface aspect sync,
 * 60 FPS render thread, Gboard-compatible IME bridge, haptics, and multi-touch dispatch.
 */
public class RustCraftActivity extends Activity implements SurfaceHolder.Callback {
    private static final String TAG = "RustCraftActivity";
    private static final String IME_SENTINEL = "                                ";

    private GameSurfaceView surfaceView;
    private RenderThread renderThread;
    private Vibrator vibrator;
    private volatile boolean isSurfaceReady = false;
    private volatile boolean isKeyboardVisible = false;
    private volatile boolean wasImeInsetVisible = false;
    private volatile long lastRumbleMs = 0L;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            getWindow().getAttributes().layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        }

        vibrator = (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);

        surfaceView = new GameSurfaceView(this);
        surfaceView.getHolder().addCallback(this);
        surfaceView.setFocusable(true);
        surfaceView.setFocusableInTouchMode(true);
        surfaceView.setHapticFeedbackEnabled(true);
        surfaceView.requestFocus();

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            surfaceView.setOnApplyWindowInsetsListener((v, insets) -> {
                boolean imeNow = insets.isVisible(WindowInsets.Type.ime());
                if (wasImeInsetVisible && !imeNow && isKeyboardVisible) {
                    isKeyboardVisible = false;
                    RustCraftNative.nativeOnKeyboardDismissed();
                    hideSystemUI();
                }
                wasImeInsetVisible = imeNow;
                return insets;
            });
        }

        setContentView(surfaceView);

        DisplayMetrics dm = getResources().getDisplayMetrics();
        int screenW = Math.max(dm.widthPixels, dm.heightPixels);
        int screenH = Math.min(dm.widthPixels, dm.heightPixels);

        int renderH = 540;
        int renderW = Math.max(960, Math.round(540.0f * ((float) screenW / (float) screenH)));
        renderW = (renderW + 3) & ~3;

        File internalFilesDir = getFilesDir();
        extractAssetsDir("soundtracks", new File(internalFilesDir, "soundtracks"));
        extractAssetsDir("mods", new File(internalFilesDir, "mods"));

        Log.i(TAG, "Initializing RustCraft (" + renderW + "x" + renderH + ") at: " + internalFilesDir.getAbsolutePath());
        boolean initOk = RustCraftNative.nativeInit(renderW, renderH, 1337, internalFilesDir.getAbsolutePath());
        if (!initOk) {
            Log.e(TAG, "Failed to initialize RustCraft native engine!");
        } else if (!RustCraftNative.nativeIsHardwareAccelerated()) {
            String backend = RustCraftNative.nativeGetRendererBackend();
            Log.w(TAG, "RustCraft is running on Software Rasterizer fallback (" + backend + ")!");
            showFallbackWarning();
        }

        hideSystemUI();
    }

    private void updateGestureExclusion(int viewW, int viewH) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || surfaceView == null || viewW <= 0 || viewH <= 0) {
            return;
        }
        float density = getResources().getDisplayMetrics().density;
        int maxExcludeH = Math.min(viewH, Math.round(200.0f * density));
        int edgeW = Math.min(viewW / 3, Math.round(96.0f * density));
        List<Rect> rects = new ArrayList<>(2);
        rects.add(new Rect(0, viewH - maxExcludeH, edgeW, viewH));
        rects.add(new Rect(viewW - edgeW, viewH - maxExcludeH, viewW, viewH));
        surfaceView.setSystemGestureExclusionRects(rects);
    }

    private void showFallbackWarning() {
        runOnUiThread(() -> {
            if (isFinishing() || (Build.VERSION.SDK_INT >= Build.VERSION_CODES.JELLY_BEAN_MR1 && isDestroyed())) {
                return;
            }
            new AlertDialog.Builder(RustCraftActivity.this)
                    .setTitle("Performance Warning")
                    .setMessage("Failed to initialize hardware graphics acceleration (OpenGL / GLES).\n\n"
                            + "The game has started in Software Rasterizer fallback mode. "
                            + "Performance on mobile devices will be significantly lower.")
                    .setPositiveButton("OK", null)
                    .setIcon(android.R.drawable.ic_dialog_alert)
                    .setCancelable(true)
                    .show();

            Toast.makeText(
                    RustCraftActivity.this,
                    "RustCraft: Software Rasterizer active (reduced performance)",
                    Toast.LENGTH_LONG
            ).show();
        });
    }

    private void extractAssetsDir(String assetDir, File targetDir) {
        try {
            String[] list = getAssets().list(assetDir);
            if (list == null || list.length == 0) {
                return;
            }
            if (!targetDir.exists()) {
                targetDir.mkdirs();
            }
            for (String file : list) {
                String subAsset = assetDir.isEmpty() ? file : (assetDir + "/" + file);
                File targetFile = new File(targetDir, file);
                String[] subList = null;
                try {
                    subList = getAssets().list(subAsset);
                } catch (java.io.IOException ignored) {}

                if (subList != null && subList.length > 0) {
                    extractAssetsDir(subAsset, targetFile);
                } else {
                    try (java.io.InputStream in = getAssets().open(subAsset)) {
                        if (targetFile.getParentFile() != null && !targetFile.getParentFile().exists()) {
                            targetFile.getParentFile().mkdirs();
                        }
                        if (!targetFile.exists() || targetFile.length() == 0 || file.endsWith(".json")) {
                            try (java.io.OutputStream out = new java.io.FileOutputStream(targetFile)) {
                                byte[] buf = new byte[16384];
                                int len;
                                while ((len = in.read(buf)) > 0) {
                                    out.write(buf, 0, len);
                                }
                            }
                        }
                    } catch (java.io.FileNotFoundException e) {
                        if (!targetFile.exists()) {
                            targetFile.mkdirs();
                        }
                    } catch (java.io.IOException e) {
                        Log.w(TAG, "Failed reading asset: " + subAsset, e);
                    }
                }
            }
        } catch (java.io.IOException e) {
            Log.w(TAG, "Could not extract asset directory: " + assetDir, e);
        }
    }

    private void hideSystemUI() {
        if (getWindow() == null || getWindow().peekDecorView() == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            final WindowInsetsController insetsController = getWindow().getInsetsController();
            if (insetsController != null) {
                insetsController.hide(WindowInsets.Type.statusBars() | WindowInsets.Type.navigationBars());
                insetsController.setSystemBarsBehavior(
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                );
            }
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_FULLSCREEN
                            | View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            );
        }
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && !isKeyboardVisible) {
            hideSystemUI();
        }
    }

    public void setKeyboardVisible(final boolean visible) {
        if (isKeyboardVisible == visible) {
            return;
        }
        isKeyboardVisible = visible;
        runOnUiThread(() -> {
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null && surfaceView != null) {
                if (visible) {
                    surfaceView.requestFocus();
                    imm.restartInput(surfaceView);
                    imm.showSoftInput(surfaceView, 0);
                } else {
                    wasImeInsetVisible = false;
                    imm.hideSoftInputFromWindow(surfaceView.getWindowToken(), 0);
                    hideSystemUI();
                }
            }
        });
    }

    private void triggerHapticTick() {
        if (surfaceView == null) {
            return;
        }
        surfaceView.post(() -> surfaceView.performHapticFeedback(
                HapticFeedbackConstants.KEYBOARD_TAP,
                HapticFeedbackConstants.FLAG_IGNORE_GLOBAL_SETTING
        ));
    }

    private void triggerRumble() {
        long now = System.currentTimeMillis();
        if (vibrator == null || !vibrator.hasVibrator() || now - lastRumbleMs < 55L) {
            return;
        }
        lastRumbleMs = now;
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                vibrator.vibrate(VibrationEffect.createOneShot(32L, 145));
            } else {
                vibrator.vibrate(32L);
            }
        } catch (Throwable ignored) {}
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        int w = surfaceView != null ? surfaceView.getWidth() : 0;
        int h = surfaceView != null ? surfaceView.getHeight() : 0;
        Log.i(TAG, "surfaceCreated (" + w + "x" + h + ")");
        RustCraftNative.nativeSurfaceChanged(holder.getSurface(), w, h);
        updateGestureExclusion(w, h);
        isSurfaceReady = true;

        if (renderThread == null) {
            renderThread = new RenderThread();
            renderThread.start();
        }
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        Log.i(TAG, "surfaceChanged: " + width + "x" + height);
        RustCraftNative.nativeSurfaceChanged(holder.getSurface(), width, height);
        updateGestureExclusion(width, height);
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        Log.i(TAG, "surfaceDestroyed");
        isSurfaceReady = false;
        RustCraftNative.nativeSetSurface(null);

        if (renderThread != null) {
            renderThread.stopRunning();
            try {
                renderThread.join(500);
            } catch (InterruptedException ignored) {}
            renderThread = null;
        }
    }

    private void handleMotionTouch(MotionEvent event) {
        final int action = event.getActionMasked();
        final float viewW = surfaceView != null && surfaceView.getWidth() > 0
                ? (float) surfaceView.getWidth()
                : (float) getResources().getDisplayMetrics().widthPixels;
        final float viewH = surfaceView != null && surfaceView.getHeight() > 0
                ? (float) surfaceView.getHeight()
                : (float) getResources().getDisplayMetrics().heightPixels;

        if (action == MotionEvent.ACTION_MOVE) {
            final int pointerCount = event.getPointerCount();
            for (int i = 0; i < pointerCount; i++) {
                RustCraftNative.nativeTouchEvent(
                        MotionEvent.ACTION_MOVE,
                        event.getPointerId(i),
                        event.getX(i),
                        event.getY(i),
                        viewW,
                        viewH
                );
            }
        } else if (action == MotionEvent.ACTION_CANCEL) {
            RustCraftNative.nativeTouchEvent(MotionEvent.ACTION_CANCEL, 0, 0.0f, 0.0f, viewW, viewH);
        } else {
            final int pointerIndex = event.getActionIndex();
            final int pointerId = event.getPointerId(pointerIndex);
            RustCraftNative.nativeTouchEvent(
                    action,
                    pointerId,
                    event.getX(pointerIndex),
                    event.getY(pointerIndex),
                    viewW,
                    viewH
            );
        }
    }

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (surfaceView == null) {
            handleMotionTouch(event);
            return true;
        }
        return super.onTouchEvent(event);
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (keyCode == KeyEvent.KEYCODE_BACK) {
            if (isKeyboardVisible) {
                setKeyboardVisible(false);
                RustCraftNative.nativeOnKeyboardDismissed();
                return true;
            }
            RustCraftNative.nativeKeyEvent(111, true);
            RustCraftNative.nativeKeyEvent(111, false);
            return true;
        }

        RustCraftNative.nativeKeyEvent(keyCode, true);
        return super.onKeyDown(keyCode, event);
    }

    @Override
    public boolean onKeyUp(int keyCode, KeyEvent event) {
        RustCraftNative.nativeKeyEvent(keyCode, false);
        return super.onKeyUp(keyCode, event);
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if ((event.getSource() & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
                || (event.getSource() & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD) {
            float lx = event.getAxisValue(MotionEvent.AXIS_X);
            float ly = event.getAxisValue(MotionEvent.AXIS_Y);
            float rx = event.getAxisValue(MotionEvent.AXIS_Z);
            float ry = event.getAxisValue(MotionEvent.AXIS_RZ);

            float lt = event.getAxisValue(MotionEvent.AXIS_LTRIGGER);
            if (lt == 0.0f) {
                lt = event.getAxisValue(MotionEvent.AXIS_BRAKE);
            }
            float rt = event.getAxisValue(MotionEvent.AXIS_RTRIGGER);
            if (rt == 0.0f) {
                rt = event.getAxisValue(MotionEvent.AXIS_GAS);
            }

            float hatX = event.getAxisValue(MotionEvent.AXIS_HAT_X);
            float hatY = event.getAxisValue(MotionEvent.AXIS_HAT_Y);

            RustCraftNative.nativeAxisEvent(lx, ly, rx, ry, lt, rt, hatX, hatY);
            return true;
        }
        return super.onGenericMotionEvent(event);
    }

    @Override
    protected void onPause() {
        super.onPause();
        setKeyboardVisible(false);
        RustCraftNative.nativeSaveAndPause();
    }

    @Override
    protected void onDestroy() {
        super.onDestroy();
        RustCraftNative.nativeDestroy();
    }

    /**
     * Custom SurfaceView with single-dispatch multi-touch and Gboard-compatible IME InputConnection.
     */
    private class GameSurfaceView extends SurfaceView {
        public GameSurfaceView(Context context) {
            super(context);
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            handleMotionTouch(event);
            return true;
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            outAttrs.actionLabel = null;
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            outAttrs.imeOptions = EditorInfo.IME_ACTION_DONE
                    | EditorInfo.IME_FLAG_NO_FULLSCREEN
                    | EditorInfo.IME_FLAG_NO_EXTRACT_UI;

            return new BaseInputConnection(this, false) {
                private String activeComposing = "";

                @Override
                public CharSequence getTextBeforeCursor(int length, int flags) {
                    int n = Math.max(1, Math.min(length, IME_SENTINEL.length()));
                    return IME_SENTINEL.substring(0, n);
                }

                @Override
                public boolean setComposingText(CharSequence text, int newCursorPosition) {
                    String next = text != null ? text.toString() : "";
                    int common = 0;
                    int maxCommon = Math.min(activeComposing.length(), next.length());
                    while (common < maxCommon && activeComposing.charAt(common) == next.charAt(common)) {
                        common++;
                    }
                    for (int i = common; i < activeComposing.length(); i++) {
                        RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, true);
                        RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, false);
                    }
                    if (next.length() > common) {
                        RustCraftNative.nativeTextInput(next.substring(common));
                    }
                    activeComposing = next;
                    return true;
                }

                @Override
                public boolean finishComposingText() {
                    activeComposing = "";
                    return true;
                }

                @Override
                public boolean commitText(CharSequence text, int newCursorPosition) {
                    String s = text != null ? text.toString() : "";
                    if (!activeComposing.isEmpty()) {
                        setComposingText(s, newCursorPosition);
                        activeComposing = "";
                    } else if (!s.isEmpty()) {
                        RustCraftNative.nativeTextInput(s);
                    }
                    return true;
                }

                @Override
                public boolean deleteSurroundingText(int beforeLength, int afterLength) {
                    activeComposing = "";
                    int count = Math.max(0, beforeLength);
                    for (int i = 0; i < count; i++) {
                        RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, true);
                        RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, false);
                    }
                    return true;
                }

                @Override
                public boolean performEditorAction(int actionCode) {
                    activeComposing = "";
                    RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, true);
                    RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, false);
                    setKeyboardVisible(false);
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent event) {
                    if (event.getAction() == KeyEvent.ACTION_DOWN) {
                        if (event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                                || event.getKeyCode() == KeyEvent.KEYCODE_NUMPAD_ENTER) {
                            activeComposing = "";
                            RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, true);
                            RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, false);
                            setKeyboardVisible(false);
                            return true;
                        } else if (event.getKeyCode() == KeyEvent.KEYCODE_DEL) {
                            activeComposing = "";
                            RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, true);
                            RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, false);
                            return true;
                        }
                    }
                    return super.sendKeyEvent(event);
                }
            };
        }
    }

    /**
     * Dedicated render thread targeting 60 FPS frame stepping and ANativeWindow blitting.
     */
    private class RenderThread extends Thread {
        private volatile boolean running = true;

        public void stopRunning() {
            running = false;
        }

        @Override
        public void run() {
            long lastTime = System.nanoTime();
            final long targetFrameNs = 1_000_000_000L / 60L;

            while (running) {
                if (isSurfaceReady) {
                    long now = System.nanoTime();
                    float dt = (now - lastTime) / 1_000_000_000.0f;
                    lastTime = now;

                    int flags = RustCraftNative.nativeStep(dt);
                    if (flags < 0) {
                        continue;
                    }

                    if ((flags & 8) != 0) {
                        runOnUiThread(() -> RustCraftActivity.this.finish());
                        break;
                    }

                    if ((flags & 16) != 0) {
                        triggerHapticTick();
                    }
                    if ((flags & 32) != 0) {
                        triggerRumble();
                    }

                    boolean wantKeyboard = (flags & 1) != 0;
                    if (wantKeyboard != isKeyboardVisible) {
                        setKeyboardVisible(wantKeyboard);
                    }

                    long frameTimeNs = System.nanoTime() - now;
                    long sleepNs = targetFrameNs - frameTimeNs;
                    if (sleepNs > 1_000_000L) {
                        try {
                            Thread.sleep(sleepNs / 1_000_000L);
                        } catch (InterruptedException ignored) {}
                    }
                } else {
                    try {
                        Thread.sleep(16);
                    } catch (InterruptedException ignored) {}
                }
            }
        }
    }
}
