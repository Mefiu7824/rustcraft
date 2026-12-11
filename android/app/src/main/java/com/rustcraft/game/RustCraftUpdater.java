package com.rustcraft.game;

import android.content.Context;
import android.content.pm.PackageInfo;
import android.net.wifi.WifiManager;
import android.util.Log;

import java.io.BufferedReader;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import java.util.ArrayList;
import java.util.Enumeration;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * Startup Over-The-Air (OTA) auto-updater for Android.
 * Discovers `dev_update_server.py` over UDP LAN broadcast (port 26657) or `updater.txt` URL,
 * hot-patches `mods/` & `soundtracks/` in `filesDir`, and stages verified read-only
 * `librustcraft_<sha256>.so` inside `codeCacheDir/ota/` prior to `System.load()`.
 */
public final class RustCraftUpdater {
    private static final String TAG = "RustCraftUpdater";
    public static final int OTA_DISCOVERY_PORT = 26657;
    public static final int OTA_HTTP_PORT = 26658;
    private static final String PING_PAYLOAD = "RUSTCRAFT_OTA_PING:android";
    private static final String SERVER_PREFIX = "RUSTCRAFT_OTA_SERVER";
    private static final int MAX_ZIP_ENTRIES = 4096;
    private static final long MAX_ZIP_ENTRY_BYTES = 32L * 1024L * 1024L;
    private static final long MAX_ZIP_TOTAL_BYTES = 128L * 1024L * 1024L;

    public interface Listener {
        void onStatus(String stageTitle, String metaLine, String statsLine, int progressPercent);
        boolean isCancelled();
    }

    public static final class Result {
        public final File patchedSoFile;
        public final boolean updatedEngineNow;
        public final String failureWarning;

        public Result(File patchedSoFile, boolean updatedEngineNow, String failureWarning) {
            this.patchedSoFile = patchedSoFile;
            this.updatedEngineNow = updatedEngineNow;
            this.failureWarning = failureWarning;
        }
    }

    private static final class Config {
        boolean enabled = false;
        boolean lanDiscovery = false;
        boolean allowInsecureHttp = false;
        String signingKey = null;
        String customUrl = null;
        int lanTimeoutMs = 450;
    }

    /**
     * Clears stale OTA `.so` patches whenever the user installs a newer base `RustCraft.apk` via ADB/USB.
     *
     * @return true if this is a fresh APK install or APK upgrade (bundled assets should be extracted).
     */
    public static boolean syncBaseApkInstallState(Context context) {
        File metaDir = new File(context.getFilesDir(), "ota");
        File codeOtaDir = new File(context.getCodeCacheDir(), "ota");
        if (!metaDir.exists()) {
            metaDir.mkdirs();
        }
        long currentUpdateTime = getApkUpdateTime(context);
        File stampFile = new File(metaDir, "apk_update_time.txt");
        String prevStamp = readSmallFile(stampFile);
        String currentStamp = Long.toString(currentUpdateTime);

        ensureExampleConfig(context);

        if (currentStamp.equals(prevStamp)) {
            return false;
        }

        Log.i(TAG, "Base APK install timestamp changed (" + prevStamp + " -> " + currentStamp + "); clearing old OTA cache.");
        cleanCodeOtaDir(codeOtaDir, null);
        new File(metaDir, "active_so_sha256.txt").delete();
        new File(metaDir, "assets_sha256.txt").delete();
        new File(metaDir, "base_apk_so_sha256.txt").delete();
        writeSmallFile(stampFile, currentStamp);
        return true;
    }

    public static Result checkAndPatch(Context context, Listener listener) {
        File metaDir = new File(context.getFilesDir(), "ota");
        File codeOtaDir = new File(context.getCodeCacheDir(), "ota");
        metaDir.mkdirs();
        codeOtaDir.mkdirs();

        File existingPatchedSo = resolveInstalledPatchSo(metaDir, codeOtaDir);
        Config cfg = loadConfig(context);
        if (!cfg.enabled || cfg.signingKey == null || cfg.signingKey.isEmpty() || listener.isCancelled()) {
            if (cfg.enabled && (cfg.signingKey == null || cfg.signingKey.isEmpty())) {
                Log.w(TAG, "OTA skipped: signing_key must be configured in updater.txt");
            }
            return new Result(existingPatchedSo, false, null);
        }

        List<String> candidates = new ArrayList<>();
        if (cfg.lanDiscovery) {
            String lanUrl = discoverLanServer(context, cfg.lanTimeoutMs, listener);
            if (lanUrl != null) {
                Log.i(TAG, "Discovered LAN OTA server: " + lanUrl);
                addUnique(candidates, lanUrl);
            }
        }
        if (cfg.customUrl != null && !cfg.customUrl.isEmpty()) {
            addUnique(candidates, cfg.customUrl);
        }
        String savedUrl = readSmallFile(new File(metaDir, "last_server.txt"));
        if (!savedUrl.isEmpty()) {
            addUnique(candidates, savedUrl);
        }

        if (candidates.isEmpty() || listener.isCancelled()) {
            return new Result(existingPatchedSo, false, null);
        }

        String activeBaseUrl = null;
        Map<String, String> manifest = null;
        for (String base : candidates) {
            if (listener.isCancelled()) {
                return new Result(existingPatchedSo, false, null);
            }
            if (!isAllowedOtaUrl(base, cfg.allowInsecureHttp)) {
                Log.w(TAG, "OTA rejected insecure URL (HTTPS required): " + base);
                continue;
            }
            int timeoutMs = base.equals(cfg.customUrl) ? 2400 : 900;
            String text = fetchText(joinUrl(base, "manifest.txt"), timeoutMs);
            if (text != null) {
                if (!verifyManifestHmac(text, cfg.signingKey)) {
                    Log.w(TAG, "OTA rejected unsigned or tampered manifest from " + base);
                    continue;
                }
                Map<String, String> parsed = parseKeyValues(text);
                if (!parsed.isEmpty()) {
                    activeBaseUrl = base;
                    manifest = parsed;
                    break;
                }
            }
        }

        if (manifest == null || activeBaseUrl == null) {
            return new Result(existingPatchedSo, false, null);
        }

        writeSmallFile(new File(metaDir, "last_server.txt"), activeBaseUrl);

        // 1. Update mods/ & soundtracks/ bundle if changed
        String remoteAssetsSha = lowerOrEmpty(manifest.get("android_assets_sha256"));
        long remoteAssetsSize = parseLong(manifest.get("android_assets_size"));
        String remoteAssetsUrl = manifest.get("android_assets_url");
        if (remoteAssetsSha.length() == 64 && remoteAssetsSize > 0 && remoteAssetsUrl != null && !remoteAssetsUrl.isEmpty()) {
            File assetsShaFile = new File(metaDir, "assets_sha256.txt");
            String localAssetsSha = lowerOrEmpty(readSmallFile(assetsShaFile));
            if (!remoteAssetsSha.equals(localAssetsSha) && !listener.isCancelled()) {
                File tmpZip = new File(metaDir, "assets_patch.zip");
                String assetsMeta = "Paczka modow / zasobow  •  SHA " + remoteAssetsSha.substring(0, 8);
                listener.onStatus("Pobieranie zasobow (mods / soundtracks)...", assetsMeta, "Laczenie z serwerem OTA...", -1);
                String resolvedAssetsUrl = joinUrl(activeBaseUrl, remoteAssetsUrl);
                if (isAllowedOtaUrl(resolvedAssetsUrl, cfg.allowInsecureHttp) && downloadVerified(
                        resolvedAssetsUrl,
                        tmpZip,
                        remoteAssetsSize,
                        remoteAssetsSha,
                        "Pobieranie zasobow (mods / soundtracks)...",
                        assetsMeta,
                        listener
                )) {
                    listener.onStatus("Rozpakowywanie zasobow...", assetsMeta, "Suma SHA-256 zweryfikowana", 100);
                    if (extractZipSafely(tmpZip, context.getFilesDir())) {
                        writeSmallFile(assetsShaFile, remoteAssetsSha);
                    }
                    tmpZip.delete();
                }
            }
        }

        // 2. Update native librustcraft.so if changed
        String remoteSoSha = lowerOrEmpty(manifest.get("android_sha256"));
        long remoteSoSize = parseLong(manifest.get("android_size"));
        String remoteSoUrl = manifest.get("android_url");
        if (remoteSoSha.length() != 64 || remoteSoSize <= 0 || remoteSoUrl == null || remoteSoUrl.isEmpty()) {
            return new Result(existingPatchedSo, false, null);
        }

        String currentSoSha = resolveCurrentEngineSha256(context, metaDir, existingPatchedSo);
        if (remoteSoSha.equals(currentSoSha)) {
            Log.i(TAG, "Native engine already matches OTA SHA-256 (" + remoteSoSha.substring(0, 12) + ")");
            return new Result(existingPatchedSo, false, null);
        }

        String verLabel = manifest.get("android_version");
        String metaLine = ((verLabel != null && !verLabel.isEmpty()) ? ("Build " + verLabel + "  •  ") : "")
                + "SHA " + remoteSoSha.substring(0, 8);
        String stageTitle = "Pobieranie nowego silnika (librustcraft.so)...";
        listener.onStatus(stageTitle, metaLine, "Laczenie z serwerem OTA...", -1);

        File tmpSo = new File(codeOtaDir, "librustcraft_download.tmp");
        if (tmpSo.exists()) {
            tmpSo.setWritable(true, true);
            tmpSo.delete();
        }

        String resolvedSoUrl = joinUrl(activeBaseUrl, remoteSoUrl);
        if (!isAllowedOtaUrl(resolvedSoUrl, cfg.allowInsecureHttp) || !downloadVerified(
                resolvedSoUrl,
                tmpSo,
                remoteSoSize,
                remoteSoSha,
                stageTitle,
                metaLine,
                listener
        )) {
            tmpSo.delete();
            String warn = listener.isCancelled() ? null : "Aktualizacja OTA nie powiodla sie — uruchomiono dotychczasowa wersje";
            return new Result(existingPatchedSo, false, warn);
        }

        if (!verifyElfMagic(tmpSo)) {
            Log.e(TAG, "Rejected downloaded .so: invalid ELF header magic");
            tmpSo.delete();
            return new Result(existingPatchedSo, false, "Odrzucono uszkodzony plik .so (brak naglowka ELF)");
        }

        File finalSo = new File(codeOtaDir, "librustcraft_" + remoteSoSha.substring(0, 16) + ".so");
        if (finalSo.exists()) {
            finalSo.setWritable(true, true);
            finalSo.delete();
        }
        if (!tmpSo.renameTo(finalSo)) {
            tmpSo.delete();
            return new Result(existingPatchedSo, false, "Blad zapisu latki OTA — uruchomiono dotychczasowa wersje");
        }

        finalSo.setReadable(true, true);
        finalSo.setExecutable(true, true);
        finalSo.setWritable(false, false);
        finalSo.setReadOnly();

        writeSmallFile(new File(metaDir, "active_so_sha256.txt"), remoteSoSha + "|" + finalSo.getName());
        cleanCodeOtaDir(codeOtaDir, finalSo.getName());
        Log.i(TAG, "Staged new OTA native engine: " + finalSo.getAbsolutePath());
        return new Result(finalSo, true, null);
    }

    private static File resolveInstalledPatchSo(File metaDir, File codeOtaDir) {
        String record = readSmallFile(new File(metaDir, "active_so_sha256.txt"));
        int sep = record.indexOf('|');
        if (sep != 64) {
            return null;
        }
        String fileName = record.substring(sep + 1).trim();
        if (fileName.isEmpty() || fileName.contains("/")) {
            return null;
        }
        File f = new File(codeOtaDir, fileName);
        return (f.isFile() && f.length() > 32768) ? f : null;
    }

    private static String resolveCurrentEngineSha256(Context context, File metaDir, File existingPatchedSo) {
        if (existingPatchedSo != null) {
            String record = readSmallFile(new File(metaDir, "active_so_sha256.txt"));
            int sep = record.indexOf('|');
            if (sep == 64) {
                return record.substring(0, 64).toLowerCase(Locale.ROOT);
            }
        }
        File cacheFile = new File(metaDir, "base_apk_so_sha256.txt");
        String cached = readSmallFile(cacheFile);
        if (cached.length() == 64) {
            return cached.toLowerCase(Locale.ROOT);
        }
        File baseSo = new File(context.getApplicationInfo().nativeLibraryDir, "librustcraft.so");
        if (baseSo.isFile()) {
            String sha = sha256File(baseSo);
            if (sha != null && sha.length() == 64) {
                writeSmallFile(cacheFile, sha);
                return sha;
            }
        }
        return "";
    }

    private static String discoverLanServer(Context context, int timeoutMs, Listener listener) {
        WifiManager.MulticastLock mcastLock = null;
        try {
            WifiManager wm = (WifiManager) context.getApplicationContext().getSystemService(Context.WIFI_SERVICE);
            if (wm != null) {
                mcastLock = wm.createMulticastLock("rustcraft_ota_lock");
                mcastLock.setReferenceCounted(false);
                mcastLock.acquire();
            }
        } catch (Throwable ignored) {}

        DatagramSocket socket = null;
        try {
            try {
                socket = new DatagramSocket(OTA_DISCOVERY_PORT);
            } catch (Exception e) {
                socket = new DatagramSocket();
            }
            socket.setBroadcast(true);
            socket.setSoTimeout(60);

            byte[] pingBytes = PING_PAYLOAD.getBytes(StandardCharsets.UTF_8);
            List<InetAddress> broadcastTargets = collectBroadcastAddresses();
            sendBroadcastPings(socket, pingBytes, broadcastTargets);

            long start = System.currentTimeMillis();
            boolean resent = false;
            byte[] recvBuf = new byte[512];

            while (System.currentTimeMillis() - start < timeoutMs && !listener.isCancelled()) {
                if (!resent && System.currentTimeMillis() - start >= (timeoutMs / 2)) {
                    resent = true;
                    sendBroadcastPings(socket, pingBytes, broadcastTargets);
                }
                try {
                    DatagramPacket pkt = new DatagramPacket(recvBuf, recvBuf.length);
                    socket.receive(pkt);
                    String msg = new String(pkt.getData(), 0, pkt.getLength(), StandardCharsets.UTF_8).trim();
                    if (msg.startsWith(SERVER_PREFIX)) {
                        String rest = msg.substring(SERVER_PREFIX.length());
                        if (rest.startsWith(":")) {
                            rest = rest.substring(1);
                        }
                        if (rest.startsWith("http://") || rest.startsWith("https://")) {
                            return normalizeBaseUrl(rest);
                        }
                        int port = OTA_HTTP_PORT;
                        int colon = rest.indexOf(':');
                        String portStr = colon >= 0 ? rest.substring(0, colon) : rest;
                        try {
                            port = Integer.parseInt(portStr.trim());
                        } catch (NumberFormatException ignored) {}
                        return "http://" + pkt.getAddress().getHostAddress() + ":" + port;
                    }
                } catch (SocketTimeoutException ignored) {}
            }
        } catch (Throwable t) {
            Log.d(TAG, "LAN OTA discovery skipped: " + t.getMessage());
        } finally {
            if (socket != null) {
                socket.close();
            }
            if (mcastLock != null && mcastLock.isHeld()) {
                try {
                    mcastLock.release();
                } catch (Throwable ignored) {}
            }
        }
        return null;
    }

    private static List<InetAddress> collectBroadcastAddresses() {
        List<InetAddress> list = new ArrayList<>();
        try {
            list.add(InetAddress.getByName("255.255.255.255"));
            Enumeration<NetworkInterface> ifaces = NetworkInterface.getNetworkInterfaces();
            while (ifaces != null && ifaces.hasMoreElements()) {
                NetworkInterface nif = ifaces.nextElement();
                if (!nif.isUp() || nif.isLoopback()) {
                    continue;
                }
                for (InterfaceAddress ia : nif.getInterfaceAddresses()) {
                    InetAddress bcast = ia.getBroadcast();
                    if (bcast != null && !list.contains(bcast)) {
                        list.add(bcast);
                    }
                }
            }
        } catch (Throwable ignored) {}
        return list;
    }

    private static void sendBroadcastPings(DatagramSocket socket, byte[] payload, List<InetAddress> targets) {
        for (InetAddress addr : targets) {
            try {
                socket.send(new DatagramPacket(payload, payload.length, addr, OTA_DISCOVERY_PORT));
            } catch (IOException ignored) {}
        }
    }

    private static String fetchText(String urlStr, int connectTimeoutMs) {
        HttpURLConnection conn = null;
        try {
            conn = (HttpURLConnection) new URL(urlStr).openConnection();
            conn.setConnectTimeout(connectTimeoutMs);
            conn.setReadTimeout(4000);
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("User-Agent", "RustCraft-Android-OTA/1.0");
            if (conn.getResponseCode() != 200) {
                return null;
            }
            try (InputStream in = conn.getInputStream();
                 ByteArrayOutputStream out = new ByteArrayOutputStream()) {
                byte[] buf = new byte[4096];
                int n;
                while ((n = in.read(buf)) > 0 && out.size() < 131072) {
                    out.write(buf, 0, n);
                }
                return new String(out.toByteArray(), StandardCharsets.UTF_8);
            }
        } catch (Throwable ignored) {
            return null;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static boolean downloadVerified(
            String urlStr,
            File dest,
            long expectedSize,
            String expectedSha256,
            String stageTitle,
            String metaLine,
            Listener listener
    ) {
        HttpURLConnection conn = null;
        try {
            conn = (HttpURLConnection) new URL(urlStr).openConnection();
            conn.setConnectTimeout(3000);
            conn.setReadTimeout(15000);
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("User-Agent", "RustCraft-Android-OTA/1.0");
            if (conn.getResponseCode() != 200) {
                return false;
            }
            long total = expectedSize > 0 ? expectedSize : conn.getContentLengthLong();
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            long downloaded = 0L;
            long startMs = System.currentTimeMillis();
            long lastUiMs = 0L;

            try (InputStream in = conn.getInputStream();
                 FileOutputStream out = new FileOutputStream(dest)) {
                byte[] buf = new byte[65536];
                int n;
                while ((n = in.read(buf)) > 0) {
                    if (listener.isCancelled()) {
                        return false;
                    }
                    out.write(buf, 0, n);
                    md.update(buf, 0, n);
                    downloaded += n;
                    if (expectedSize > 0 && downloaded > expectedSize) {
                        return false;
                    }
                    long now = System.currentTimeMillis();
                    if (now - lastUiMs >= 40L || downloaded == total) {
                        lastUiMs = now;
                        double elapsedSec = Math.max(0.05, (now - startMs) / 1000.0);
                        double mbDone = downloaded / (1024.0 * 1024.0);
                        double mbSpeed = mbDone / elapsedSec;
                        int pct = total > 0 ? (int) Math.min(100L, (downloaded * 100L) / total) : -1;
                        String stats = total > 0
                                ? String.format(Locale.US, "%.2f / %.2f MB   •   %.1f MB/s", mbDone, total / (1024.0 * 1024.0), mbSpeed)
                                : String.format(Locale.US, "%.2f MB   •   %.1f MB/s", mbDone, mbSpeed);
                        listener.onStatus(stageTitle, metaLine, stats, pct);
                    }
                }
                out.getFD().sync();
            }

            if (expectedSize > 0 && downloaded != expectedSize) {
                return false;
            }
            String actualSha = toHex(md.digest());
            return actualSha.equalsIgnoreCase(expectedSha256);
        } catch (Throwable t) {
            Log.w(TAG, "OTA download failed for " + urlStr + ": " + t.getMessage());
            return false;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static boolean extractZipSafely(File zipFile, File destRoot) {
        try {
            String canonicalRoot = destRoot.getCanonicalPath() + File.separator;
            try (ZipInputStream zis = new ZipInputStream(new FileInputStream(zipFile))) {
                byte[] buf = new byte[16384];
                ZipEntry entry;
                int entryCount = 0;
                long totalBytes = 0L;
                while ((entry = zis.getNextEntry()) != null) {
                    entryCount++;
                    if (entryCount > MAX_ZIP_ENTRIES) {
                        Log.e(TAG, "Rejected OTA zip: too many entries");
                        return false;
                    }
                    if (entry.isDirectory()) {
                        continue;
                    }
                    File outFile = new File(destRoot, entry.getName());
                    String canonicalOut = outFile.getCanonicalPath();
                    if (!canonicalOut.startsWith(canonicalRoot)) {
                        continue;
                    }
                    File parent = outFile.getParentFile();
                    if (parent != null && !parent.exists()) {
                        parent.mkdirs();
                    }
                    File tmpOut = new File(outFile.getAbsolutePath() + ".ota_tmp");
                    long entryBytes = 0L;
                    try (FileOutputStream fos = new FileOutputStream(tmpOut)) {
                        int n;
                        while ((n = zis.read(buf)) > 0) {
                            entryBytes += n;
                            totalBytes += n;
                            if (entryBytes > MAX_ZIP_ENTRY_BYTES || totalBytes > MAX_ZIP_TOTAL_BYTES) {
                                Log.e(TAG, "Rejected OTA zip: uncompressed size limit exceeded");
                                fos.close();
                                tmpOut.delete();
                                return false;
                            }
                            fos.write(buf, 0, n);
                        }
                    }
                    if (!tmpOut.renameTo(outFile)) {
                        outFile.delete();
                        if (!tmpOut.renameTo(outFile)) {
                            tmpOut.delete();
                            return false;
                        }
                    }
                }
            }
            return true;
        } catch (Throwable t) {
            Log.w(TAG, "Failed extracting OTA assets zip", t);
            return false;
        }
    }

    private static boolean verifyElfMagic(File file) {
        try (FileInputStream in = new FileInputStream(file)) {
            byte[] hdr = new byte[4];
            return in.read(hdr) == 4
                    && hdr[0] == 0x7F && hdr[1] == 'E' && hdr[2] == 'L' && hdr[3] == 'F';
        } catch (IOException e) {
            return false;
        }
    }

    private static Config loadConfig(Context context) {
        Config cfg = new Config();
        File extDir = context.getExternalFilesDir(null);
        File cfgFile = (extDir != null && new File(extDir, "updater.txt").isFile())
                ? new File(extDir, "updater.txt")
                : new File(context.getFilesDir(), "updater.txt");
        if (!cfgFile.isFile()) {
            return cfg;
        }
        String raw = readSmallFile(cfgFile);
        for (String rawLine : raw.split("\n")) {
            String line = rawLine.trim();
            if (line.isEmpty() || line.startsWith("#") || line.startsWith(";")) {
                continue;
            }
            int eq = line.indexOf('=');
            if (eq < 0) {
                if (line.startsWith("http://") || line.startsWith("https://")) {
                    cfg.customUrl = normalizeBaseUrl(line);
                }
                continue;
            }
            String k = line.substring(0, eq).trim().toLowerCase(Locale.ROOT);
            String v = line.substring(eq + 1).trim();
            if ("enabled".equals(k)) {
                cfg.enabled = !"false".equalsIgnoreCase(v) && !"0".equals(v) && !"off".equalsIgnoreCase(v);
            } else if ("lan".equals(k) || "lan_discovery".equals(k)) {
                cfg.lanDiscovery = !"false".equalsIgnoreCase(v) && !"0".equals(v) && !"off".equalsIgnoreCase(v);
            } else if ("url".equals(k) || "server".equals(k) || "server_url".equals(k)) {
                if (!v.isEmpty()) {
                    cfg.customUrl = normalizeBaseUrl(v);
                }
            } else if ("timeout_ms".equals(k) || "lan_timeout_ms".equals(k)) {
                try {
                    cfg.lanTimeoutMs = Math.max(100, Math.min(10000, Integer.parseInt(v)));
                } catch (NumberFormatException ignored) {}
            } else if ("signing_key".equals(k) || "secret".equals(k) || "ota_secret".equals(k)) {
                if (!v.isEmpty()) {
                    cfg.signingKey = v;
                }
            } else if ("allow_insecure_http".equals(k)) {
                cfg.allowInsecureHttp = "true".equalsIgnoreCase(v) || "1".equals(v) || "yes".equalsIgnoreCase(v) || "on".equalsIgnoreCase(v);
            }
        }
        return cfg;
    }

    private static void ensureExampleConfig(Context context) {
        try {
            File extDir = context.getExternalFilesDir(null);
            if (extDir != null) {
                extDir.mkdirs();
                File example = new File(extDir, "updater.txt.example");
                if (!example.exists()) {
                    writeSmallFile(example,
                            "# Rename to updater.txt to enable authenticated RustCraft OTA updates\n"
                                    + "enabled=false\n"
                                    + "lan_discovery=false\n"
                                    + "allow_insecure_http=false\n"
                                    + "# signing_key=replace-with-shared-secret\n"
                                    + "# url=https://updates.example.com\n");
                }
            }
        } catch (Throwable ignored) {}
    }

    private static void cleanCodeOtaDir(File codeOtaDir, String keepFileName) {
        File[] files = codeOtaDir.listFiles();
        if (files == null) {
            return;
        }
        String loadedSource = RustCraftNative.getLoadedSource();
        for (File f : files) {
            if (keepFileName != null && keepFileName.equals(f.getName())) {
                continue;
            }
            if (loadedSource.equals(f.getAbsolutePath())) {
                continue;
            }
            try {
                f.setWritable(true, true);
                f.delete();
            } catch (Throwable ignored) {}
        }
    }

    private static boolean isAllowedOtaUrl(String url, boolean allowInsecureHttp) {
        if (url == null) {
            return false;
        }
        String trimmed = url.trim();
        for (int i = 0; i < trimmed.length(); i++) {
            char c = trimmed.charAt(i);
            if (c <= 0x20 || c == 0x7F) {
                return false;
            }
        }
        return trimmed.startsWith("https://") || (allowInsecureHttp && trimmed.startsWith("http://"));
    }

    private static boolean verifyManifestHmac(String text, String signingKey) {
        if (signingKey == null || signingKey.isEmpty() || text == null) {
            return false;
        }
        String provided = null;
        StringBuilder canonical = new StringBuilder();
        for (String rawLine : text.split("\n")) {
            String line = rawLine.trim();
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            int eq = line.indexOf('=');
            if (eq > 0 && "manifest_hmac_sha256".equals(line.substring(0, eq).trim())) {
                provided = line.substring(eq + 1).trim().toLowerCase(Locale.ROOT);
                continue;
            }
            if (canonical.length() > 0) {
                canonical.append('\n');
            }
            canonical.append(line);
        }
        if (provided == null || provided.length() != 64) {
            return false;
        }
        try {
            Mac mac = Mac.getInstance("HmacSHA256");
            mac.init(new SecretKeySpec(signingKey.getBytes(StandardCharsets.UTF_8), "HmacSHA256"));
            String expected = toHex(mac.doFinal(canonical.toString().getBytes(StandardCharsets.UTF_8)));
            return MessageDigest.isEqual(
                    expected.getBytes(StandardCharsets.US_ASCII),
                    provided.getBytes(StandardCharsets.US_ASCII)
            );
        } catch (Throwable t) {
            Log.e(TAG, "HMAC verification failed", t);
            return false;
        }
    }

    private static Map<String, String> parseKeyValues(String text) {
        Map<String, String> map = new HashMap<>();
        for (String rawLine : text.split("\n")) {
            String line = rawLine.trim();
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            int eq = line.indexOf('=');
            if (eq > 0) {
                map.put(line.substring(0, eq).trim(), line.substring(eq + 1).trim());
            }
        }
        return map;
    }

    private static String normalizeBaseUrl(String url) {
        String s = url.trim();
        while (s.endsWith("/")) {
            s = s.substring(0, s.length() - 1);
        }
        if (s.endsWith("/manifest.txt")) {
            s = s.substring(0, s.length() - "/manifest.txt".length());
        }
        if (!s.startsWith("http://") && !s.startsWith("https://")) {
            s = "http://" + s;
        }
        return s;
    }

    private static String joinUrl(String baseUrl, String path) {
        String p = path.trim();
        if (p.startsWith("http://") || p.startsWith("https://")) {
            return p;
        }
        while (p.startsWith("/")) {
            p = p.substring(1);
        }
        return normalizeBaseUrl(baseUrl) + "/" + p;
    }

    private static void addUnique(List<String> list, String url) {
        String norm = normalizeBaseUrl(url);
        if (!list.contains(norm)) {
            list.add(norm);
        }
    }

    private static long getApkUpdateTime(Context context) {
        try {
            PackageInfo pi = context.getPackageManager().getPackageInfo(context.getPackageName(), 0);
            return pi.lastUpdateTime;
        } catch (Throwable ignored) {
            return 0L;
        }
    }

    private static String sha256File(File file) {
        try (FileInputStream in = new FileInputStream(file)) {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] buf = new byte[65536];
            int n;
            while ((n = in.read(buf)) > 0) {
                md.update(buf, 0, n);
            }
            return toHex(md.digest());
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static String toHex(byte[] bytes) {
        StringBuilder sb = new StringBuilder(bytes.length * 2);
        for (byte b : bytes) {
            sb.append(Character.forDigit((b >> 4) & 0xF, 16));
            sb.append(Character.forDigit(b & 0xF, 16));
        }
        return sb.toString();
    }

    private static String readSmallFile(File file) {
        if (!file.isFile()) {
            return "";
        }
        try (BufferedReader br = new BufferedReader(new InputStreamReader(new FileInputStream(file), StandardCharsets.UTF_8))) {
            StringBuilder sb = new StringBuilder();
            String line;
            while ((line = br.readLine()) != null) {
                if (sb.length() > 0) {
                    sb.append('\n');
                }
                sb.append(line);
            }
            return sb.toString().trim();
        } catch (IOException ignored) {
            return "";
        }
    }

    private static void writeSmallFile(File file, String content) {
        try {
            File parent = file.getParentFile();
            if (parent != null && !parent.exists()) {
                parent.mkdirs();
            }
            try (FileOutputStream fos = new FileOutputStream(file)) {
                fos.write(content.getBytes(StandardCharsets.UTF_8));
            }
        } catch (IOException ignored) {}
    }

    private static String lowerOrEmpty(String s) {
        return s == null ? "" : s.trim().toLowerCase(Locale.ROOT);
    }

    private static long parseLong(String s) {
        if (s == null) {
            return 0L;
        }
        try {
            return Long.parseLong(s.trim());
        } catch (NumberFormatException e) {
            return 0L;
        }
    }
}
