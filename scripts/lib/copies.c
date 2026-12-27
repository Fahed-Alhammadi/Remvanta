// The most copies of a program that ran at the same time: scripts/e2e-mac-update.sh.
//   copies <start of the program's path> <file>
// It looks every two milliseconds while the file is there, and keeps the number in it. The overlap of an
// app that opens itself again before it has ended is far too short for pgrep. Only what the system opened counts: a
// program the app starts itself looks like the app for the first two milliseconds.
#include <libproc.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static int opened(pid_t id) {
    struct proc_bsdinfo about;
    return proc_pidinfo(id, PROC_PIDTBSDINFO, 0, &about, sizeof about) == sizeof about && about.pbi_ppid == 1;
}

int main(int count, char **given) {
    if (count != 3) return 64;
    static pid_t all[8192];
    char path[PROC_PIDPATHINFO_MAXSIZE];
    int most = 0;
    while (access(given[2], F_OK) == 0) {
        int now = 0, found = proc_listallpids(all, sizeof all);
        for (int i = 0; i < found; i++)
            if (proc_pidpath(all[i], path, sizeof path) > 0 && strncmp(path, given[1], strlen(given[1])) == 0 && opened(all[i])) now++;
        if (now > most) {
            most = now;
            FILE *file = fopen(given[2], "r+");
            if (!file) break;
            fprintf(file, "%d\n", most);
            fclose(file);
        }
        usleep(2000);
    }
    return 0;
}
