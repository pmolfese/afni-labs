#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    char *end;
    float threshold = strtof(argv[2], &end);
    if (end == argv[2] || *end || !isfinite(threshold)) return 1;
    THD_3dim_dataset *ds = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(ds)) return 1;
    DSET_load(ds);
    if (!DSET_LOADED(ds)) {
        DSET_delete(ds);
        return 1;
    }
    for (int iv = 0; iv < DSET_NVALS(ds); ++iv) {
        if (!DSET_BRICK_FDRCURVE(ds, iv)) {
            printf("%s missing\n", DSET_BRICK_LABEL(ds, iv));
            continue;
        }
        float z = THD_fdrcurve_zval(ds, iv, threshold);
        double q = z > 0 ? 2.0 * qg(z) : 1.0;
        printf("%s %.8f\n", DSET_BRICK_LABEL(ds, iv), q);
    }
    DSET_delete(ds);
    return 0;
}
