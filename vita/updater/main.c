/*
 * vita/updater/main.c — Companion atomic EBOOT swapper & app relauncher (`app0:updater.bin`).
 * Invoked by RustCraft via `sceAppMgrLoadExec("app0:updater.bin", NULL, NULL)` so `eboot.bin`
 * is unloaded before `app0:` is unmounted and `ux0:app/RUSTCRAFT/eboot.bin` is replaced.
 */

#include <psp2/appmgr.h>
#include <psp2/io/fcntl.h>
#include <psp2/io/stat.h>
#include <psp2/kernel/processmgr.h>
#include <psp2/kernel/threadmgr.h>
#include <stdint.h>

#define STAGED_EBOOT "ux0:data/rustcraft/update/eboot.bin.new"
#define TMP_EBOOT    "ux0:app/RUSTCRAFT/eboot.bin.tmp"
#define BACKUP_EBOOT "ux0:app/RUSTCRAFT/eboot.bin.bak"
#define FINAL_EBOOT  "ux0:app/RUSTCRAFT/eboot.bin"
#define UPDATER_LOG  "ux0:data/rustcraft/update/updater_last.log"

static void write_log(const char *msg) {
    SceUID fd = sceIoOpen(UPDATER_LOG, SCE_O_WRONLY | SCE_O_CREAT | SCE_O_TRUNC, 0777);
    if (fd >= 0) {
        uint32_t len = 0;
        while (msg[len] != '\0') {
            len++;
        }
        sceIoWrite(fd, msg, len);
        sceIoClose(fd);
    }
}

static int copy_staged_file(const char *src_path, const char *dst_path) {
    SceUID in_fd = sceIoOpen(src_path, SCE_O_RDONLY, 0);
    if (in_fd < 0) {
        return -1;
    }

    uint8_t magic[4] = {0, 0, 0, 0};
    if (sceIoRead(in_fd, magic, 4) != 4 ||
        magic[0] != 'S' || magic[1] != 'C' || magic[2] != 'E' || magic[3] != '\0') {
        sceIoClose(in_fd);
        return -2;
    }
    sceIoLseek(in_fd, 0, SCE_SEEK_SET);

    SceUID out_fd = sceIoOpen(dst_path, SCE_O_WRONLY | SCE_O_CREAT | SCE_O_TRUNC, 0777);
    if (out_fd < 0) {
        sceIoClose(in_fd);
        return -3;
    }

    static uint8_t buf[65536];
    int total = 0;
    for (;;) {
        int n = sceIoRead(in_fd, buf, sizeof(buf));
        if (n < 0) {
            sceIoClose(in_fd);
            sceIoClose(out_fd);
            sceIoRemove(dst_path);
            return -4;
        }
        if (n == 0) {
            break;
        }
        int written = 0;
        while (written < n) {
            int w = sceIoWrite(out_fd, buf + written, n - written);
            if (w <= 0) {
                sceIoClose(in_fd);
                sceIoClose(out_fd);
                sceIoRemove(dst_path);
                return -5;
            }
            written += w;
        }
        total += n;
    }

    sceIoClose(in_fd);
    sceIoClose(out_fd);
    return (total >= 32768) ? 0 : -6;
}

int main(int argc, char *argv[]) {
    (void)argc;
    (void)argv;

    sceKernelDelayThread(150 * 1000);
    sceAppMgrUmount("app0:");

    if (copy_staged_file(STAGED_EBOOT, TMP_EBOOT) == 0) {
        sceIoRemove(BACKUP_EBOOT);
        int backed_up = (sceIoRename(FINAL_EBOOT, BACKUP_EBOOT) == 0);
        if (!backed_up) {
            sceIoRemove(FINAL_EBOOT);
        }
        if (sceIoRename(TMP_EBOOT, FINAL_EBOOT) == 0) {
            sceIoRemove(BACKUP_EBOOT);
            sceIoRemove(STAGED_EBOOT);
            write_log("OK: eboot.bin updated successfully\n");
        } else {
            if (backed_up) {
                sceIoRename(BACKUP_EBOOT, FINAL_EBOOT);
            }
            sceIoRemove(TMP_EBOOT);
            write_log("ERR: sceIoRename failed — restored backup eboot.bin\n");
        }
    } else {
        write_log("ERR: copy_staged_file failed — existing eboot.bin untouched\n");
    }

    sceIoSync("ux0:", 0);

    int rc = sceAppMgrLaunchAppByUri(0x20000, "psgm:play?titleid=RUSTCRAFT");
    if (rc < 0) {
        sceAppMgrLaunchAppByName(0x60000, "RUSTCRAFT", "");
    }

    sceKernelDelayThread(400 * 1000);
    return sceKernelExitProcess(0);
}
