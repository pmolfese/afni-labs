#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc != 4) return 1;
    char *end;
    float fraction = strtof(argv[2], &end);
    if (*end || !isfinite(fraction) || fraction < 0.1f || fraction > 0.9f) return 1;
    if (strcmp(argv[3], "0") && strcmp(argv[3], "1")) return 1;

    THD_3dim_dataset *ds = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(ds)) return 1;
    DSET_load(ds);
    if (!DSET_LOADED(ds) || DSET_NVALS(ds) != 1) { DSET_delete(ds); return 1; }
    THD_automask_set_clipfrac(fraction);
    THD_automask_set_gradualize(atoi(argv[3]));
    byte *mask = THD_automask(ds);
    if (!mask) { DSET_delete(ds); return 1; }
    int n = DSET_NVOX(ds);
    printf("%d\n", THD_countmask(n, mask));
    for (int i = 0; i < n; i++) putchar(mask[i] ? '1' : '0');
    putchar('\n');
    free(mask);
    DSET_delete(ds);
    return 0;
}
