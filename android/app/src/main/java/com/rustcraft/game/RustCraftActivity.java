package com.rustcraft.game;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.hardware.input.InputManager;
import android.os.Build;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.text.InputType;
import android.util.DisplayMetrics;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.HapticFeedbackConstants;
import android.view.InputDevice;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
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
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Main Android Activity hosting the RustCraft native engine.
 * Runs asynchronous startup OTA hot-patching (`RustCraftUpdater`) prior to `System.load()`,
 * then drives fullscreen immersive surface sync, 60 FPS render loop, IME bridge, and haptics.
 */
public class RustCraftActivity extends Activity implements SurfaceHolder.Callback {
    private static final String TAG = "RustCraftActivity";
    private static final String IME_SENTINEL = "                                ";

    private GameSurfaceView surfaceView;
    private LinearLayout otaOverlayCard;
    private TextView otaMetaView;
    private TextView otaStatusView;
    private TextView otaStatsView;
    private VoxelProgressBarView otaProgressBar;

    private RenderThread renderThread;
    private Vibrator vibrator;
    private InputManager inputManager;
    private InputManager.InputDeviceListener inputDeviceListener;

    private final Object surfaceLock = new Object();
    private final ExecutorService lifecycleExecutor = Executors.newSingleThreadExecutor(r -> {
        Thread t = new Thread(r, "RustCraft-Lifecycle");
        t.setDaemon(true);
        return t;
    });
    private Surface pendingSurface = null;
    private int pendingSurfaceW = 0;
    private int pendingSurfaceH = 0;

    private volatile boolean isEngineInitialized = false;
    private volatile boolean isSurfaceReady = false;
    private volatile boolean isActivityPaused = false;
    private volatile boolean isKeyboardVisible = false;
    private volatile boolean wasImeInsetVisible = false;
    private volatile boolean otaSkipRequested = false;
    private volatile boolean activityDestroyed = false;
    private volatile long lastRumbleMs = 0L;
    private volatile int lastGamepadDeviceId = -1;
    private volatile boolean wantPointerCapture = false;
    private volatile boolean pointerCaptureActive = false;
    private volatile long lastMouseSecondaryMs = 0L;
    private int pendingDeadAccent = 0;
    private boolean hasCapturedTouchpadLast = false;
    private float lastCapturedTouchpadX = 0.0f;
    private float lastCapturedTouchpadY = 0.0f;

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
        inputManager = (InputManager) getSystemService(Context.INPUT_SERVICE);
        if (inputManager != null) {
            inputDeviceListener = new InputManager.InputDeviceListener() {
                @Override
                public void onInputDeviceAdded(int deviceId) {
                    syncConnectedGamepads();
                }

                @Override
                public void onInputDeviceRemoved(int deviceId) {
                    syncConnectedGamepads();
                }

                @Override
                public void onInputDeviceChanged(int deviceId) {
                    syncConnectedGamepads();
                }
            };
            inputManager.registerInputDeviceListener(inputDeviceListener, null);
        }

        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(Color.rgb(18, 22, 31));

        surfaceView = new GameSurfaceView(this);
        surfaceView.getHolder().addCallback(this);
        surfaceView.setFocusable(true);
        surfaceView.setFocusableInTouchMode(true);
        surfaceView.setHapticFeedbackEnabled(true);
        root.addView(surfaceView, new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
        ));

        buildOtaOverlay(root);

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            surfaceView.setOnApplyWindowInsetsListener((v, insets) -> {
                boolean imeNow = insets.isVisible(WindowInsets.Type.ime());
                if (wasImeInsetVisible && !imeNow && isKeyboardVisible && isEngineInitialized) {
                    isKeyboardVisible = false;
                    RustCraftNative.nativeOnKeyboardDismissed();
                    hideSystemUI();
                }
                wasImeInsetVisible = imeNow;
                return insets;
            });
        }

        setContentView(root);
        surfaceView.requestFocus();
        hideSystemUI();

        DisplayMetrics dm = getResources().getDisplayMetrics();
        int screenW = Math.max(dm.widthPixels, dm.heightPixels);
        int screenH = Math.min(dm.widthPixels, dm.heightPixels);
        final int renderH = 540;
        final int renderW = (Math.max(960, Math.round(540.0f * ((float) screenW / (float) screenH))) + 3) & ~3;
        final File internalFilesDir = getFilesDir();

        Thread bootstrapThread = new Thread(() -> bootstrapAndStartEngine(renderW, renderH, internalFilesDir), "RustCraft-Bootstrap");
        bootstrapThread.start();
    }

    private void buildOtaOverlay(FrameLayout root) {
        float dp = getResources().getDisplayMetrics().density;
        otaOverlayCard = new LinearLayout(this);
        otaOverlayCard.setOrientation(LinearLayout.VERTICAL);
        otaOverlayCard.setGravity(Gravity.CENTER_HORIZONTAL);
        int padH = Math.round(28 * dp);
        int padV = Math.round(20 * dp);
        otaOverlayCard.setPadding(padH, padV, padH, padV);

        GradientDrawable cardBg = new GradientDrawable();
        cardBg.setColor(Color.argb(246, 24, 31, 44));
        cardBg.setCornerRadius(6 * dp);
        cardBg.setStroke(Math.max(2, Math.round(2 * dp)), Color.rgb(74, 217, 116));
        otaOverlayCard.setBackground(cardBg);
        otaOverlayCard.setVisibility(View.GONE);

        // Header row with voxel grass-block icon + title
        LinearLayout headerRow = new LinearLayout(this);
        headerRow.setOrientation(LinearLayout.HORIZONTAL);
        headerRow.setGravity(Gravity.CENTER_VERTICAL);

        View blockIcon = new GrassBlockIconView(this);
        LinearLayout.LayoutParams iconLp = new LinearLayout.LayoutParams(
                Math.round(22 * dp),
                Math.round(22 * dp)
        );
        iconLp.rightMargin = Math.round(10 * dp);
        headerRow.addView(blockIcon, iconLp);

        TextView titleView = new TextView(this);
        titleView.setText("RUSTCRAFT OTA UPDATER");
        titleView.setTextColor(Color.WHITE);
        titleView.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        titleView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        titleView.setShadowLayer(3f, 2f, 2f, Color.rgb(8, 11, 16));
        headerRow.addView(titleView);
        otaOverlayCard.addView(headerRow);

        View divider = new View(this);
        divider.setBackgroundColor(Color.rgb(42, 54, 74));
        LinearLayout.LayoutParams divLp = new LinearLayout.LayoutParams(
                Math.round(380 * dp),
                Math.max(1, Math.round(1.5f * dp))
        );
        divLp.topMargin = Math.round(10 * dp);
        otaOverlayCard.addView(divider, divLp);

        otaMetaView = new TextView(this);
        otaMetaView.setText("");
        otaMetaView.setTextColor(Color.rgb(126, 232, 158));
        otaMetaView.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        otaMetaView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        LinearLayout.LayoutParams metaLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
        );
        metaLp.topMargin = Math.round(9 * dp);
        otaOverlayCard.addView(otaMetaView, metaLp);

        otaStatusView = new TextView(this);
        otaStatusView.setText("Szukanie serwera aktualizacji w Wi-Fi...");
        otaStatusView.setTextColor(Color.rgb(236, 242, 248));
        otaStatusView.setTypeface(Typeface.MONOSPACE, Typeface.NORMAL);
        otaStatusView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12);
        LinearLayout.LayoutParams statusLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
        );
        statusLp.topMargin = Math.round(6 * dp);
        otaOverlayCard.addView(otaStatusView, statusLp);

        otaProgressBar = new VoxelProgressBarView(this);
        LinearLayout.LayoutParams barLp = new LinearLayout.LayoutParams(
                Math.round(380 * dp),
                Math.round(30 * dp)
        );
        barLp.topMargin = Math.round(12 * dp);
        otaOverlayCard.addView(otaProgressBar, barLp);

        otaStatsView = new TextView(this);
        otaStatsView.setText("");
        otaStatsView.setTextColor(Color.rgb(184, 199, 217));
        otaStatsView.setTypeface(Typeface.MONOSPACE, Typeface.NORMAL);
        otaStatsView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        LinearLayout.LayoutParams statsLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
        );
        statsLp.topMargin = Math.round(9 * dp);
        otaOverlayCard.addView(otaStatsView, statsLp);

        TextView skipBtn = new TextView(this);
        skipBtn.setText("[ Pomin aktualizacje ]");
        skipBtn.setTextColor(Color.rgb(144, 164, 184));
        skipBtn.setTypeface(Typeface.MONOSPACE, Typeface.BOLD);
        skipBtn.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11);
        skipBtn.setPadding(Math.round(12 * dp), Math.round(6 * dp), Math.round(12 * dp), Math.round(4 * dp));
        skipBtn.setOnClickListener(v -> otaSkipRequested = true);
        LinearLayout.LayoutParams hintLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
        );
        hintLp.topMargin = Math.round(6 * dp);
        otaOverlayCard.addView(skipBtn, hintLp);

        FrameLayout.LayoutParams cardLp = new FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER
        );
        root.addView(otaOverlayCard, cardLp);
    }

    private void bootstrapAndStartEngine(int renderW, int renderH, File internalFilesDir) {
        boolean baseApkUpdated = RustCraftUpdater.syncBaseApkInstallState(this);
        extractAssetsDir("soundtracks", new File(internalFilesDir, "soundtracks"), baseApkUpdated);
        extractAssetsDir("mods", new File(internalFilesDir, "mods"), baseApkUpdated);

        RustCraftUpdater.Result otaResult = RustCraftUpdater.checkAndPatch(this, new RustCraftUpdater.Listener() {
            @Override
            public void onStatus(final String stageTitle, final String metaLine, final String statsLine, final int progressPercent) {
                runOnUiThread(() -> {
                    if (otaOverlayCard != null && !isEngineInitialized) {
                        otaOverlayCard.setVisibility(View.VISIBLE);
                        otaMetaView.setText(metaLine != null ? metaLine : "");
                        otaStatusView.setText(stageTitle != null ? stageTitle : "");
                        otaStatsView.setText(statsLine != null ? statsLine : "");
                        otaProgressBar.setProgress(progressPercent);
                    }
                });
            }

            @Override
            public boolean isCancelled() {
                return otaSkipRequested || activityDestroyed || isFinishing();
            }
        });

        if (activityDestroyed || isFinishing()) {
            return;
        }

        String desiredSource = RustCraftNative.describeSource(otaResult.patchedSoFile);
        if (RustCraftNative.isLoaded() && !desiredSource.equals(RustCraftNative.getLoadedSource())) {
            Log.i(TAG, "Cached process already has an older .so mapped; restarting process for clean hot-patch...");
            runOnUiThread(this::restartProcessForPatchedLibrary);
            return;
        }

        RustCraftNative.loadEngine(otaResult.patchedSoFile);

        Log.i(TAG, "Initializing RustCraft (" + renderW + "x" + renderH + ") at: " + internalFilesDir.getAbsolutePath());
        final boolean initOk = RustCraftNative.nativeInit(renderW, renderH, 1337, internalFilesDir.getAbsolutePath());
        if (!initOk) {
            Log.e(TAG, "Failed to initialize RustCraft native engine!");
            return;
        }

        isEngineInitialized = true;
        syncConnectedGamepads();
        final boolean hwAccel = RustCraftNative.nativeIsHardwareAccelerated();
        final String backend = hwAccel ? "" : RustCraftNative.nativeGetRendererBackend();
        final boolean patchedNow = otaResult.updatedEngineNow;
        final String otaFailureWarning = otaResult.failureWarning;

        synchronized (surfaceLock) {
            if (pendingSurface != null && pendingSurface.isValid()) {
                RustCraftNative.nativeSurfaceChanged(pendingSurface, pendingSurfaceW, pendingSurfaceH);
                isSurfaceReady = true;
                if (renderThread == null) {
                    renderThread = new RenderThread();
                    renderThread.start();
                }
            }
        }

        runOnUiThread(() -> {
            if (otaOverlayCard != null) {
                otaOverlayCard.setVisibility(View.GONE);
            }
            if (patchedNow) {
                Toast.makeText(RustCraftActivity.this, "RustCraft zaktualizowany przez Wi-Fi!", Toast.LENGTH_SHORT).show();
            } else if (otaFailureWarning != null) {
                Toast.makeText(RustCraftActivity.this, otaFailureWarning, Toast.LENGTH_LONG).show();
            }
            if (!hwAccel) {
                Log.w(TAG, "RustCraft is running on Software Rasterizer fallback (" + backend + ")!");
                showFallbackWarning();
            }
            hideSystemUI();
        });
    }

    private void restartProcessForPatchedLibrary() {
        Intent restart = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (restart != null) {
            restart.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
            startActivity(restart);
        }
        finish();
        Runtime.getRuntime().exit(0);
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
        if (isFinishing() || (Build.VERSION.SDK_INT >= Build.VERSION_CODES.JELLY_BEAN_MR1 && isDestroyed())) {
            return;
        }
        new AlertDialog.Builder(RustCraftActivity.this)
                .setTitle("Performance Warning")
                .setMessage("Failed to initialize hardware graphics acceleration (Vulkan / OpenGL ES).\n\n"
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
    }

    private void extractAssetsDir(String assetDir, File targetDir, boolean overwriteJson) {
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
                    extractAssetsDir(subAsset, targetFile, overwriteJson);
                } else {
                    try (java.io.InputStream in = getAssets().open(subAsset)) {
                        if (targetFile.getParentFile() != null && !targetFile.getParentFile().exists()) {
                            targetFile.getParentFile().mkdirs();
                        }
                        if (!targetFile.exists() || targetFile.length() == 0 || (overwriteJson && file.endsWith(".json"))) {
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
        if (hasFocus && wantPointerCapture && !isActivityPaused) {
            applyPointerCaptureOnUiThread(true);
        } else if (!hasFocus && pointerCaptureActive) {
            pointerCaptureActive = false;
            hasCapturedTouchpadLast = false;
            if (isEngineInitialized) {
                RustCraftNative.safePointerCaptureChanged(false);
            }
        }
    }

    private void setPointerCaptureDesired(final boolean want) {
        wantPointerCapture = want;
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || surfaceView == null) {
            return;
        }
        runOnUiThread(() -> applyPointerCaptureOnUiThread(want));
    }

    private void applyPointerCaptureOnUiThread(boolean want) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || surfaceView == null) {
            return;
        }
        if (want) {
            if (!isActivityPaused && hasWindowFocus() && !surfaceView.hasPointerCapture()) {
                surfaceView.requestFocus();
                surfaceView.requestPointerCapture();
            }
        } else {
            if (surfaceView.hasPointerCapture()) {
                surfaceView.releasePointerCapture();
            }
            if (pointerCaptureActive) {
                pointerCaptureActive = false;
                hasCapturedTouchpadLast = false;
                if (isEngineInitialized) {
                    RustCraftNative.safePointerCaptureChanged(false);
                }
            }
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
        if (now - lastRumbleMs < 55L) {
            return;
        }
        Vibrator targetVib = null;
        int devId = lastGamepadDeviceId;
        if (devId >= 0) {
            InputDevice gpDev = InputDevice.getDevice(devId);
            if (gpDev != null) {
                Vibrator gpVib = gpDev.getVibrator();
                if (gpVib != null && gpVib.hasVibrator()) {
                    targetVib = gpVib;
                }
            }
        }
        if (targetVib == null && vibrator != null && vibrator.hasVibrator()) {
            targetVib = vibrator;
        }
        if (targetVib == null) {
            return;
        }
        lastRumbleMs = now;
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                targetVib.vibrate(VibrationEffect.createOneShot(32L, 145));
            } else {
                targetVib.vibrate(32L);
            }
        } catch (Throwable ignored) {}
    }

    private static boolean isPhysicalGamepadDevice(InputDevice dev) {
        if (dev == null || dev.isVirtual()) {
            return false;
        }
        int sources = dev.getSources();
        return (sources & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (sources & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK;
    }

    private static boolean isPhysicalMouseDevice(InputDevice dev) {
        if (dev == null || dev.isVirtual()) {
            return false;
        }
        int sources = dev.getSources();
        if ((sources & InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE
                || (sources & InputDevice.SOURCE_TOUCHPAD) == InputDevice.SOURCE_TOUCHPAD) {
            return true;
        }
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                && (sources & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE;
    }

    private static boolean isPhysicalKeyboardDevice(InputDevice dev) {
        if (dev == null || dev.isVirtual()) {
            return false;
        }
        int sources = dev.getSources();
        return (sources & InputDevice.SOURCE_KEYBOARD) == InputDevice.SOURCE_KEYBOARD
                && dev.getKeyboardType() == InputDevice.KEYBOARD_TYPE_ALPHABETIC;
    }

    private static boolean isDpadKey(int keyCode) {
        return keyCode == KeyEvent.KEYCODE_DPAD_UP
                || keyCode == KeyEvent.KEYCODE_DPAD_DOWN
                || keyCode == KeyEvent.KEYCODE_DPAD_LEFT
                || keyCode == KeyEvent.KEYCODE_DPAD_RIGHT
                || keyCode == KeyEvent.KEYCODE_DPAD_CENTER;
    }

    private void syncConnectedGamepads() {
        if (!isEngineInitialized) {
            return;
        }
        boolean foundGamepad = false;
        boolean foundMouse = false;
        boolean foundKeyboard = false;
        int[] ids = InputDevice.getDeviceIds();
        if (ids != null) {
            for (int id : ids) {
                InputDevice dev = InputDevice.getDevice(id);
                if (isPhysicalGamepadDevice(dev)) {
                    foundGamepad = true;
                    if (lastGamepadDeviceId < 0) {
                        lastGamepadDeviceId = id;
                    }
                }
                if (isPhysicalMouseDevice(dev)) {
                    foundMouse = true;
                }
                if (isPhysicalKeyboardDevice(dev)) {
                    foundKeyboard = true;
                }
            }
        }
        if (!foundGamepad) {
            lastGamepadDeviceId = -1;
        }
        RustCraftNative.safeGamepadConnected(foundGamepad);
        RustCraftNative.safeInputDevicesConnected(foundMouse, foundKeyboard);
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        int w = surfaceView != null ? surfaceView.getWidth() : 0;
        int h = surfaceView != null ? surfaceView.getHeight() : 0;
        Log.i(TAG, "surfaceCreated (" + w + "x" + h + ")");
        updateGestureExclusion(w, h);

        synchronized (surfaceLock) {
            pendingSurface = holder.getSurface();
            pendingSurfaceW = w;
            pendingSurfaceH = h;
            if (!isEngineInitialized) {
                return;
            }
            RustCraftNative.nativeSurfaceChanged(pendingSurface, w, h);
            isSurfaceReady = true;
            if (renderThread == null) {
                renderThread = new RenderThread();
                renderThread.start();
            }
        }
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        Log.i(TAG, "surfaceChanged: " + width + "x" + height);
        updateGestureExclusion(width, height);
        synchronized (surfaceLock) {
            pendingSurface = holder.getSurface();
            pendingSurfaceW = width;
            pendingSurfaceH = height;
            if (isEngineInitialized) {
                RustCraftNative.nativeSurfaceChanged(pendingSurface, width, height);
            }
        }
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        Log.i(TAG, "surfaceDestroyed");
        RenderThread toJoin = null;
        synchronized (surfaceLock) {
            pendingSurface = null;
            isSurfaceReady = false;
            if (renderThread != null) {
                renderThread.stopRunning();
                toJoin = renderThread;
                renderThread = null;
            }
        }
        if (toJoin != null) {
            try {
                toJoin.join(500);
            } catch (InterruptedException ignored) {}
        }
        if (isEngineInitialized) {
            RustCraftNative.nativeSetSurface(null);
        }
    }

    private static boolean isMouseMotionEvent(MotionEvent event) {
        if (event == null) {
            return false;
        }
        int src = event.getSource();
        if ((src & InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE) {
            return true;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                && (src & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE) {
            return true;
        }
        return event.getPointerCount() > 0
                && event.getToolType(0) == MotionEvent.TOOL_TYPE_MOUSE;
    }

    private static int extractMouseButtonsMask(MotionEvent event, boolean captured) {
        int state = event.getButtonState();
        int mask = 0;
        if ((state & MotionEvent.BUTTON_PRIMARY) != 0) mask |= 1;
        if ((state & MotionEvent.BUTTON_SECONDARY) != 0) mask |= 2;
        if ((state & MotionEvent.BUTTON_TERTIARY) != 0) mask |= 4;
        if ((state & MotionEvent.BUTTON_BACK) != 0) mask |= 8;
        if ((state & MotionEvent.BUTTON_FORWARD) != 0) mask |= 16;

        int action = event.getActionMasked();
        if (!captured && mask == 0
                && (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_MOVE)) {
            mask = 1;
        }
        return mask;
    }

    private boolean handleMouseMotionEvent(MotionEvent event, boolean captured) {
        if (!isEngineInitialized) {
            return true;
        }
        final int action = event.getActionMasked();
        final int buttonsMask = extractMouseButtonsMask(event, captured);
        if ((buttonsMask & 2) != 0
                || (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M
                    && (action == MotionEvent.ACTION_BUTTON_PRESS
                        || action == MotionEvent.ACTION_BUTTON_RELEASE)
                    && event.getActionButton() == MotionEvent.BUTTON_SECONDARY)) {
            lastMouseSecondaryMs = System.currentTimeMillis();
        }

        final float viewW = surfaceView != null && surfaceView.getWidth() > 0
                ? (float) surfaceView.getWidth()
                : (float) getResources().getDisplayMetrics().widthPixels;
        final float viewH = surfaceView != null && surfaceView.getHeight() > 0
                ? (float) surfaceView.getHeight()
                : (float) getResources().getDisplayMetrics().heightPixels;

        if (action == MotionEvent.ACTION_SCROLL) {
            float vScroll = event.getAxisValue(MotionEvent.AXIS_VSCROLL);
            if (Math.abs(vScroll) > 1e-4f) {
                RustCraftNative.safeMouseEvent(
                        RustCraftNative.MOUSE_EVENT_SCROLL,
                        0.0f,
                        0.0f,
                        viewW,
                        viewH,
                        buttonsMask,
                        vScroll
                );
            }
            return true;
        }

        if (captured) {
            int src = event.getSource();
            boolean isRelativeMouse = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                    && (src & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE;
            boolean isTouchpad = !isRelativeMouse
                    && (src & InputDevice.SOURCE_TOUCHPAD) == InputDevice.SOURCE_TOUCHPAD;

            float dx = 0.0f;
            float dy = 0.0f;
            if (isTouchpad) {
                if (action == MotionEvent.ACTION_DOWN) {
                    hasCapturedTouchpadLast = true;
                    lastCapturedTouchpadX = event.getX();
                    lastCapturedTouchpadY = event.getY();
                } else if (action == MotionEvent.ACTION_MOVE) {
                    if (hasCapturedTouchpadLast) {
                        dx = event.getX() - lastCapturedTouchpadX;
                        dy = event.getY() - lastCapturedTouchpadY;
                    }
                    hasCapturedTouchpadLast = true;
                    lastCapturedTouchpadX = event.getX();
                    lastCapturedTouchpadY = event.getY();
                } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                    hasCapturedTouchpadLast = false;
                }
            } else {
                hasCapturedTouchpadLast = false;
                if (action == MotionEvent.ACTION_MOVE) {
                    int hist = event.getHistorySize();
                    for (int i = 0; i < hist; i++) {
                        dx += event.getHistoricalX(i);
                        dy += event.getHistoricalY(i);
                    }
                    dx += event.getX();
                    dy += event.getY();
                    if (dx == 0.0f && dy == 0.0f) {
                        dx = event.getAxisValue(MotionEvent.AXIS_RELATIVE_X);
                        dy = event.getAxisValue(MotionEvent.AXIS_RELATIVE_Y);
                    }
                }
            }

            RustCraftNative.safeMouseEvent(
                    RustCraftNative.MOUSE_EVENT_RELATIVE,
                    dx,
                    dy,
                    viewW,
                    viewH,
                    buttonsMask,
                    0.0f
            );
            return true;
        }

        hasCapturedTouchpadLast = false;
        if (action == MotionEvent.ACTION_HOVER_EXIT) {
            RustCraftNative.safeMouseEvent(
                    RustCraftNative.MOUSE_EVENT_HOVER_EXIT,
                    0.0f,
                    0.0f,
                    viewW,
                    viewH,
                    buttonsMask,
                    0.0f
            );
            return true;
        }

        RustCraftNative.safeMouseEvent(
                RustCraftNative.MOUSE_EVENT_ABSOLUTE,
                event.getX(),
                event.getY(),
                viewW,
                viewH,
                buttonsMask,
                0.0f
        );

        if (wantPointerCapture && !pointerCaptureActive
                && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                && surfaceView != null
                && (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_BUTTON_PRESS)) {
            applyPointerCaptureOnUiThread(true);
        }
        return true;
    }

    private void handleMotionTouch(MotionEvent event) {
        if (!isEngineInitialized) {
            return;
        }
        if (isMouseMotionEvent(event)) {
            handleMouseMotionEvent(event, false);
            return;
        }
        if (wantPointerCapture || pointerCaptureActive) {
            setPointerCaptureDesired(false);
        }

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

    private boolean handleGamepadKeyEvent(int keyCode, KeyEvent event) {
        if (isSystemPassThroughKey(keyCode)) {
            return false;
        }
        InputDevice dev = event.getDevice();
        boolean physGamepad = isPhysicalGamepadDevice(dev);
        int src = event.getSource();
        // DLACZEGO: Android SOURCE_GAMEPAD (0x401) and SOURCE_KEYBOARD (0x101) both set SOURCE_CLASS_BUTTON (0x1);
        // `(src & (SOURCE_GAMEPAD | SOURCE_JOYSTICK)) != 0` falsely matched every keyboard KeyEvent and swallowed it.
        // Require exact source bitmasks and only consume actual gamepad buttons, gamepad D-Pad, or gamepad Back.
        boolean srcGamepad = (src & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (src & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK;
        boolean gamepadDeviceOnly = physGamepad && !isPhysicalKeyboardDevice(dev);
        boolean fromGamepad = KeyEvent.isGamepadButton(keyCode)
                || (isDpadKey(keyCode) && (srcGamepad || gamepadDeviceOnly))
                || (keyCode == KeyEvent.KEYCODE_BACK && (srcGamepad || gamepadDeviceOnly));
        if (!fromGamepad) {
            return false;
        }

        int mappedKey = (keyCode == KeyEvent.KEYCODE_BACK) ? KeyEvent.KEYCODE_BUTTON_SELECT : keyCode;
        int action = event.getAction();
        if (!isEngineInitialized) {
            if (action == KeyEvent.ACTION_DOWN
                    && (mappedKey == KeyEvent.KEYCODE_BUTTON_A
                        || mappedKey == KeyEvent.KEYCODE_BUTTON_B
                        || mappedKey == KeyEvent.KEYCODE_BUTTON_START)) {
                otaSkipRequested = true;
            }
            return true;
        }

        lastGamepadDeviceId = event.getDeviceId();
        if (action == KeyEvent.ACTION_DOWN) {
            if (event.getRepeatCount() == 0) {
                if (isKeyboardVisible
                        && (mappedKey == KeyEvent.KEYCODE_BUTTON_B
                            || mappedKey == KeyEvent.KEYCODE_BUTTON_START)) {
                    setKeyboardVisible(false);
                    RustCraftNative.nativeOnKeyboardDismissed();
                    return true;
                }
                RustCraftNative.safeGamepadKeyEvent(mappedKey, true);
            }
            return true;
        } else if (action == KeyEvent.ACTION_UP) {
            RustCraftNative.safeGamepadKeyEvent(mappedKey, false);
            return true;
        }
        return false;
    }

    private static boolean isSystemPassThroughKey(int keyCode) {
        switch (keyCode) {
            case KeyEvent.KEYCODE_VOLUME_UP:
            case KeyEvent.KEYCODE_VOLUME_DOWN:
            case KeyEvent.KEYCODE_VOLUME_MUTE:
            case KeyEvent.KEYCODE_POWER:
            case KeyEvent.KEYCODE_HOME:
            case KeyEvent.KEYCODE_APP_SWITCH:
            case KeyEvent.KEYCODE_HEADSETHOOK:
            case KeyEvent.KEYCODE_MEDIA_PLAY:
            case KeyEvent.KEYCODE_MEDIA_PAUSE:
            case KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE:
            case KeyEvent.KEYCODE_MEDIA_STOP:
            case KeyEvent.KEYCODE_MEDIA_NEXT:
            case KeyEvent.KEYCODE_MEDIA_PREVIOUS:
            case KeyEvent.KEYCODE_BRIGHTNESS_UP:
            case KeyEvent.KEYCODE_BRIGHTNESS_DOWN:
            case KeyEvent.KEYCODE_CAMERA:
            case KeyEvent.KEYCODE_ASSIST:
            case KeyEvent.KEYCODE_VOICE_ASSIST:
            case KeyEvent.KEYCODE_SLEEP:
            case KeyEvent.KEYCODE_WAKEUP:
                return true;
            default:
                return false;
        }
    }

    private static boolean isHardwareKeyboardKey(int keyCode) {
        if ((keyCode >= KeyEvent.KEYCODE_0 && keyCode <= KeyEvent.KEYCODE_9)
                || (keyCode >= KeyEvent.KEYCODE_DPAD_UP && keyCode <= KeyEvent.KEYCODE_DPAD_RIGHT)
                || (keyCode >= KeyEvent.KEYCODE_A && keyCode <= KeyEvent.KEYCODE_Z)
                || (keyCode >= KeyEvent.KEYCODE_F1 && keyCode <= KeyEvent.KEYCODE_F12)
                || (keyCode >= KeyEvent.KEYCODE_NUMPAD_0 && keyCode <= KeyEvent.KEYCODE_NUMPAD_ENTER)) {
            return true;
        }
        switch (keyCode) {
            case KeyEvent.KEYCODE_COMMA:
            case KeyEvent.KEYCODE_PERIOD:
            case KeyEvent.KEYCODE_ALT_LEFT:
            case KeyEvent.KEYCODE_ALT_RIGHT:
            case KeyEvent.KEYCODE_SHIFT_LEFT:
            case KeyEvent.KEYCODE_SHIFT_RIGHT:
            case KeyEvent.KEYCODE_TAB:
            case KeyEvent.KEYCODE_SPACE:
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_DEL:
            case KeyEvent.KEYCODE_GRAVE:
            case KeyEvent.KEYCODE_MINUS:
            case KeyEvent.KEYCODE_EQUALS:
            case KeyEvent.KEYCODE_PLUS:
            case KeyEvent.KEYCODE_LEFT_BRACKET:
            case KeyEvent.KEYCODE_RIGHT_BRACKET:
            case KeyEvent.KEYCODE_BACKSLASH:
            case KeyEvent.KEYCODE_SEMICOLON:
            case KeyEvent.KEYCODE_APOSTROPHE:
            case KeyEvent.KEYCODE_SLASH:
            case KeyEvent.KEYCODE_PAGE_UP:
            case KeyEvent.KEYCODE_PAGE_DOWN:
            case KeyEvent.KEYCODE_ESCAPE:
            case KeyEvent.KEYCODE_FORWARD_DEL:
            case KeyEvent.KEYCODE_CTRL_LEFT:
            case KeyEvent.KEYCODE_CTRL_RIGHT:
            case KeyEvent.KEYCODE_CAPS_LOCK:
            case KeyEvent.KEYCODE_SCROLL_LOCK:
            case KeyEvent.KEYCODE_MOVE_HOME:
            case KeyEvent.KEYCODE_MOVE_END:
            case KeyEvent.KEYCODE_INSERT:
            case KeyEvent.KEYCODE_NUM_LOCK:
                return true;
            default:
                return false;
        }
    }

    private boolean handlePhysicalKeyboardEvent(KeyEvent event) {
        final int keyCode = event.getKeyCode();
        if (isSystemPassThroughKey(keyCode)) {
            return false;
        }

        // Prevent Android right-click Back synthesis from toggling pause or exiting menus.
        if (keyCode == KeyEvent.KEYCODE_BACK
                && ((event.getSource() & InputDevice.SOURCE_MOUSE) == InputDevice.SOURCE_MOUSE
                    || (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                        && (event.getSource() & InputDevice.SOURCE_MOUSE_RELATIVE) == InputDevice.SOURCE_MOUSE_RELATIVE)
                    || (System.currentTimeMillis() - lastMouseSecondaryMs < 180L))) {
            return true;
        }

        // Never treat soft on-screen IME synthetic key events as a physical keyboard.
        if ((event.getFlags() & KeyEvent.FLAG_SOFT_KEYBOARD) != 0) {
            return false;
        }

        final InputDevice dev = event.getDevice();
        final boolean physKeyboard = isPhysicalKeyboardDevice(dev);
        final int src = event.getSource();
        final boolean keyboardSource = (src & InputDevice.SOURCE_KEYBOARD) == InputDevice.SOURCE_KEYBOARD
                || src == InputDevice.SOURCE_UNKNOWN;
        final int action = event.getAction();
        // DLACZEGO: Accept physical alphabetic keyboards unconditionally, plus non-alphabetic/virtual
        // external keyboards (BT/USB docks, gaming keypads, DeX, Chromebook, scrcpy, emulators) for mapped PC keys,
        // while leaving non-physical KEYCODE_BACK for Android's system Back / IME-dismiss handler.
        final boolean externalMappedKey = keyboardSource
                && ((keyCode != KeyEvent.KEYCODE_BACK && isHardwareKeyboardKey(keyCode))
                    || (action == KeyEvent.ACTION_MULTIPLE && event.getCharacters() != null));
        if (!physKeyboard && !externalMappedKey) {
            return false;
        }

        if (!isEngineInitialized) {
            if (action == KeyEvent.ACTION_DOWN
                    && (keyCode == KeyEvent.KEYCODE_ESCAPE
                        || keyCode == KeyEvent.KEYCODE_ENTER
                        || keyCode == KeyEvent.KEYCODE_SPACE)) {
                otaSkipRequested = true;
            }
            return true;
        }

        if (action == KeyEvent.ACTION_DOWN) {
            if (keyCode == KeyEvent.KEYCODE_BACK) {
                if (event.getRepeatCount() == 0) {
                    RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ESCAPE, true);
                }
                return true;
            }
            if (event.getRepeatCount() == 0) {
                RustCraftNative.nativeKeyEvent(keyCode, true);
            }

            final boolean altLeftPressed = (event.getMetaState() & KeyEvent.META_ALT_LEFT_ON) != 0;
            if (RustCraftNative.nativeIsTextInputActive()
                    && !event.isCtrlPressed()
                    && !altLeftPressed
                    && !event.isMetaPressed()) {
                int ch = event.getUnicodeChar(event.getMetaState());
                if ((ch & KeyCharacterMap.COMBINING_ACCENT) != 0) {
                    pendingDeadAccent = ch & KeyCharacterMap.COMBINING_ACCENT_MASK;
                } else if (ch != 0) {
                    int resolved = ch;
                    if (pendingDeadAccent != 0) {
                        int combined = KeyCharacterMap.getDeadChar(pendingDeadAccent, ch);
                        pendingDeadAccent = 0;
                        if (combined != 0) {
                            resolved = combined;
                        }
                    }
                    if (resolved >= 32 && resolved != 127) {
                        RustCraftNative.nativeTextInput(new String(Character.toChars(resolved)));
                    }
                }
            } else {
                pendingDeadAccent = 0;
            }
            return true;
        } else if (action == KeyEvent.ACTION_UP) {
            if (keyCode == KeyEvent.KEYCODE_BACK) {
                RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ESCAPE, false);
                return true;
            }
            RustCraftNative.nativeKeyEvent(keyCode, false);
            return true;
        } else if (action == KeyEvent.ACTION_MULTIPLE) {
            if (RustCraftNative.nativeIsTextInputActive()) {
                String chars = event.getCharacters();
                if (chars != null && !chars.isEmpty()) {
                    RustCraftNative.nativeTextInput(chars);
                }
            }
            return true;
        }
        return true;
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (handleGamepadKeyEvent(event.getKeyCode(), event)) {
            return true;
        }
        if (handlePhysicalKeyboardEvent(event)) {
            return true;
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (handleGamepadKeyEvent(keyCode, event)) {
            return true;
        }
        if (handlePhysicalKeyboardEvent(event)) {
            return true;
        }
        if (!isEngineInitialized) {
            if (keyCode == KeyEvent.KEYCODE_BACK) {
                otaSkipRequested = true;
                return true;
            }
            return super.onKeyDown(keyCode, event);
        }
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

        if (event.getRepeatCount() == 0) {
            RustCraftNative.nativeKeyEvent(keyCode, true);
        }
        return super.onKeyDown(keyCode, event);
    }

    @Override
    public boolean onKeyUp(int keyCode, KeyEvent event) {
        if (handleGamepadKeyEvent(keyCode, event)) {
            return true;
        }
        if (handlePhysicalKeyboardEvent(event)) {
            return true;
        }
        if (!isEngineInitialized) {
            return super.onKeyUp(keyCode, event);
        }
        RustCraftNative.nativeKeyEvent(keyCode, false);
        return super.onKeyUp(keyCode, event);
    }

    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        if (!isEngineInitialized) {
            return super.onGenericMotionEvent(event);
        }
        if (isMouseMotionEvent(event)) {
            return handleMouseMotionEvent(event, false);
        }
        if ((event.getSource() & InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
                || (event.getSource() & InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
                || (event.getSource() & InputDevice.SOURCE_DPAD) == InputDevice.SOURCE_DPAD) {
            lastGamepadDeviceId = event.getDeviceId();
            float lx = event.getAxisValue(MotionEvent.AXIS_X);
            float ly = event.getAxisValue(MotionEvent.AXIS_Y);

            float axisZ = event.getAxisValue(MotionEvent.AXIS_Z);
            float axisRx = event.getAxisValue(MotionEvent.AXIS_RX);
            float rx = Math.abs(axisZ) >= Math.abs(axisRx) ? axisZ : axisRx;

            float axisRz = event.getAxisValue(MotionEvent.AXIS_RZ);
            float axisRy = event.getAxisValue(MotionEvent.AXIS_RY);
            float ry = Math.abs(axisRz) >= Math.abs(axisRy) ? axisRz : axisRy;

            float lt = Math.max(
                    event.getAxisValue(MotionEvent.AXIS_LTRIGGER),
                    event.getAxisValue(MotionEvent.AXIS_BRAKE)
            );
            float rt = Math.max(
                    event.getAxisValue(MotionEvent.AXIS_RTRIGGER),
                    event.getAxisValue(MotionEvent.AXIS_GAS)
            );

            float hatX = event.getAxisValue(MotionEvent.AXIS_HAT_X);
            float hatY = event.getAxisValue(MotionEvent.AXIS_HAT_Y);

            RustCraftNative.nativeAxisEvent(lx, ly, rx, ry, lt, rt, hatX, hatY);
            return true;
        }
        return super.onGenericMotionEvent(event);
    }

    @Override
    protected void onResume() {
        super.onResume();
        isActivityPaused = false;
        if (isEngineInitialized) {
            lifecycleExecutor.execute(RustCraftNative::nativeResume);
        }
        syncConnectedGamepads();
    }

    @Override
    protected void onPause() {
        isActivityPaused = true;
        super.onPause();
        setPointerCaptureDesired(false);
        setKeyboardVisible(false);
        if (isEngineInitialized) {
            lifecycleExecutor.execute(RustCraftNative::nativeSaveAndPause);
        }
    }

    @Override
    protected void onDestroy() {
        activityDestroyed = true;
        isActivityPaused = true;
        if (inputManager != null && inputDeviceListener != null) {
            inputManager.unregisterInputDeviceListener(inputDeviceListener);
            inputDeviceListener = null;
        }
        RenderThread toJoin = null;
        synchronized (surfaceLock) {
            isSurfaceReady = false;
            if (renderThread != null) {
                renderThread.stopRunning();
                toJoin = renderThread;
                renderThread = null;
            }
        }
        if (toJoin != null) {
            try {
                toJoin.join(500);
            } catch (InterruptedException ignored) {}
        }
        super.onDestroy();
        if (isEngineInitialized) {
            lifecycleExecutor.execute(RustCraftNative::nativeDestroy);
        }
        lifecycleExecutor.shutdown();
    }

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
        public boolean onHoverEvent(MotionEvent event) {
            if (isMouseMotionEvent(event)) {
                return handleMouseMotionEvent(event, false);
            }
            return super.onHoverEvent(event);
        }

        @Override
        public boolean onGenericMotionEvent(MotionEvent event) {
            if (isMouseMotionEvent(event)) {
                return handleMouseMotionEvent(event, false);
            }
            return super.onGenericMotionEvent(event);
        }

        @Override
        public boolean onCapturedPointerEvent(MotionEvent event) {
            if (event != null
                    && (event.getSource() & InputDevice.SOURCE_TOUCHSCREEN) == InputDevice.SOURCE_TOUCHSCREEN) {
                setPointerCaptureDesired(false);
                handleMotionTouch(event);
                return true;
            }
            return handleMouseMotionEvent(event, true);
        }

        @Override
        public void onPointerCaptureChange(boolean hasCapture) {
            super.onPointerCaptureChange(hasCapture);
            pointerCaptureActive = hasCapture;
            hasCapturedTouchpadLast = false;
            if (isEngineInitialized) {
                RustCraftNative.safePointerCaptureChanged(hasCapture);
            }
        }

        @Override
        public boolean dispatchKeyEventPreIme(KeyEvent event) {
            if (event != null) {
                if (handleGamepadKeyEvent(event.getKeyCode(), event)) {
                    return true;
                }
                if (handlePhysicalKeyboardEvent(event)) {
                    return true;
                }
            }
            return super.dispatchKeyEventPreIme(event);
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return isKeyboardVisible;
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
                    if (!isEngineInitialized) {
                        return true;
                    }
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
                    if (!isEngineInitialized) {
                        return true;
                    }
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
                    if (!isEngineInitialized) {
                        return true;
                    }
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
                    if (!isEngineInitialized) {
                        return true;
                    }
                    activeComposing = "";
                    RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, true);
                    RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, false);
                    setKeyboardVisible(false);
                    return true;
                }

                @Override
                public boolean sendKeyEvent(KeyEvent event) {
                    if (isEngineInitialized && event != null) {
                        int code = event.getKeyCode();
                        if (code == KeyEvent.KEYCODE_ENTER
                                || code == KeyEvent.KEYCODE_NUMPAD_ENTER) {
                            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                                activeComposing = "";
                                RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, true);
                                RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_ENTER, false);
                                setKeyboardVisible(false);
                            }
                            return true;
                        } else if (code == KeyEvent.KEYCODE_DEL) {
                            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                                activeComposing = "";
                                RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, true);
                                RustCraftNative.nativeKeyEvent(KeyEvent.KEYCODE_DEL, false);
                            }
                            return true;
                        }
                    }
                    return super.sendKeyEvent(event);
                }
            };
        }
    }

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
                if (isSurfaceReady && isEngineInitialized && !isActivityPaused) {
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

                    boolean wantCapture = (flags & 64) != 0;
                    if (wantCapture != wantPointerCapture) {
                        setPointerCaptureDesired(wantCapture);
                    }

                    long frameTimeNs = System.nanoTime() - now;
                    long sleepNs = targetFrameNs - frameTimeNs;
                    if (sleepNs > 1_000_000L) {
                        try {
                            Thread.sleep(sleepNs / 1_000_000L);
                        } catch (InterruptedException ignored) {}
                    }
                } else {
                    lastTime = System.nanoTime();
                    try {
                        Thread.sleep(32);
                    } catch (InterruptedException ignored) {}
                }
            }
        }
    }

    /**
     * Pixel-art voxel grass block icon rendered natively on Canvas for the OTA header.
     */
    private static final class GrassBlockIconView extends View {
        private final Paint paint = new Paint();

        GrassBlockIconView(Context context) {
            super(context);
            paint.setAntiAlias(false);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth();
            int h = getHeight();
            if (w <= 0 || h <= 0) {
                return;
            }
            paint.setColor(Color.rgb(10, 13, 20));
            canvas.drawRect(0, 0, w, h, paint);
            int p = Math.max(1, w / 12);
            int ix = p;
            int iy = p;
            int iw = w - 2 * p;
            int ih = h - 2 * p;
            int grassH = Math.max(2, ih / 3);

            paint.setColor(Color.rgb(122, 82, 54));
            canvas.drawRect(ix, iy + grassH, ix + iw, iy + ih, paint);
            paint.setColor(Color.rgb(89, 59, 38));
            canvas.drawRect(ix, iy + ih - 2 * p, ix + iw, iy + ih, paint);

            paint.setColor(Color.rgb(74, 217, 116));
            canvas.drawRect(ix, iy, ix + iw, iy + grassH, paint);
            paint.setColor(Color.rgb(126, 242, 157));
            canvas.drawRect(ix, iy, ix + iw, iy + Math.max(1, p), paint);
            paint.setColor(Color.rgb(62, 184, 98));
            canvas.drawRect(ix + 2 * p, iy + grassH, ix + 4 * p, iy + grassH + 2 * p, paint);
            canvas.drawRect(ix + 6 * p, iy + grassH, ix + 9 * p, iy + grassH + 2 * p, paint);
        }
    }

    /**
     * Custom 3D voxel-beveled emerald progress bar with animated shimmer stripes and centered percentage.
     */
    private static final class VoxelProgressBarView extends View {
        private final Paint paint = new Paint();
        private final Paint textPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path stripePath = new Path();
        private int progress = -1;

        VoxelProgressBarView(Context context) {
            super(context);
            float density = context.getResources().getDisplayMetrics().density;
            textPaint.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.BOLD));
            textPaint.setTextSize(12.5f * density);
            textPaint.setTextAlign(Paint.Align.CENTER);
        }

        void setProgress(int value) {
            this.progress = value;
            invalidate();
        }

        @Override
        protected void onDraw(Canvas canvas) {
            int w = getWidth();
            int h = getHeight();
            if (w <= 4 || h <= 4) {
                return;
            }
            int b = Math.max(2, h / 12);

            // Outer dark border + recessed trough
            paint.setColor(Color.rgb(11, 14, 21));
            canvas.drawRect(0, 0, w, h, paint);
            paint.setColor(Color.rgb(16, 22, 32));
            canvas.drawRect(b, b, w - b, h - b, paint);
            paint.setColor(Color.rgb(36, 47, 66));
            canvas.drawRect(b, h - 2 * b, w - b, h - b, paint);

            int innerW = w - 2 * b;
            int innerH = h - 2 * b;
            int fillX = b;
            int fillW;

            if (progress < 0) {
                fillW = Math.max(innerW / 4, 24);
                int travel = Math.max(1, innerW - fillW);
                long phase = (System.currentTimeMillis() / 8L) % (travel * 2L);
                int offset = (int) (phase <= travel ? phase : (travel * 2L - phase));
                fillX = b + offset;
            } else {
                int clamped = Math.max(0, Math.min(100, progress));
                fillW = Math.round(innerW * (clamped / 100.0f));
            }

            if (fillW > 0) {
                canvas.save();
                canvas.clipRect(fillX, b, fillX + fillW, b + innerH);

                paint.setColor(Color.rgb(66, 201, 107));
                canvas.drawRect(fillX, b, fillX + fillW, b + innerH, paint);

                // Animated diagonal shimmer stripes
                paint.setColor(Color.rgb(86, 222, 126));
                int step = Math.max(16, innerH);
                int shift = (int) ((System.currentTimeMillis() / 28L) % step);
                for (int sx = fillX - innerH + shift; sx < fillX + fillW + innerH; sx += step) {
                    stripePath.reset();
                    stripePath.moveTo(sx, b + innerH);
                    stripePath.lineTo(sx + step / 3f, b + innerH);
                    stripePath.lineTo(sx + step / 3f + innerH * 0.6f, b);
                    stripePath.lineTo(sx + innerH * 0.6f, b);
                    stripePath.close();
                    canvas.drawPath(stripePath, paint);
                }

                // Top highlight & bottom shadow bevel
                int bevel = Math.max(2, innerH / 7);
                paint.setColor(Color.rgb(126, 244, 158));
                canvas.drawRect(fillX, b, fillX + fillW, b + bevel, paint);
                paint.setColor(Color.rgb(41, 138, 72));
                canvas.drawRect(fillX, b + innerH - bevel, fillX + fillW, b + innerH, paint);

                canvas.restore();
            }

            if (progress >= 0) {
                String label = Math.max(0, Math.min(100, progress)) + "%";
                float cx = w * 0.5f;
                float cy = h * 0.5f - ((textPaint.descent() + textPaint.ascent()) * 0.5f);
                textPaint.setColor(Color.rgb(8, 12, 18));
                canvas.drawText(label, cx + 2f, cy + 2f, textPaint);
                textPaint.setColor(Color.WHITE);
                canvas.drawText(label, cx, cy, textPaint);
            }

            if (getVisibility() == View.VISIBLE) {
                postInvalidateDelayed(33L);
            }
        }
    }
}
