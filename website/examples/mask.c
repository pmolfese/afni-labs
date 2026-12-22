#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 4) return 1;
    char *end;
    float lo = strtof(argv[2], &end);
    if (end == argv[2] || *end || !isfinite(lo)) return 1;
    float hi = strtof(argv[3], &end);
    if (end == argv[3] || *end || !isfinite(hi)) return 1;

    THD_3dim_dataset *ds = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(ds)) return 1;
    byte *mask = THD_makemask(ds, 0, lo, hi);
    if (!mask) { DSET_delete(ds); return 1; }
    int n = DSET_NVOX(ds);
    printf("%d\n", THD_countmask(n, mask));
    for (int i = 0; i < n; i++) putchar(mask[i] ? '1' : '0');
    putchar('\n');
    free(mask);
    DSET_delete(ds);
    return 0;
}
