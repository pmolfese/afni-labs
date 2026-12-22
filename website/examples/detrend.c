#include "mrilib.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 5) return 1;
    int params[3], limits[] = {41, 3, 1};
    for (int i = 0; i < 3; i++) {
        char *end;
        long v = strtol(argv[i+2], &end, 10);
        if (end == argv[i+2] || *end || v < 0 || v > limits[i]) return 1;
        params[i] = (int)v;
    }
    THD_3dim_dataset *ds = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(ds)) return 1;
    DSET_load(ds);
    int n = DSET_NVALS(ds);
    if (!DSET_LOADED(ds) || n != 40 || params[0] >= DSET_NVOX(ds)) {
        DSET_delete(ds);
        return 1;
    }
    MRI_IMAGE *im = THD_extract_series(params[0], ds, 0);
    if (!im) { DSET_delete(ds); return 1; }
    float *y = MRI_FLOAT_PTR(im);
    if (params[2]) {
        for (int t = 0; t < n; t++) {
            float u = (t - 20) / 20.0f;
            y[t] += 6*u + 8*u*u;
        }
    }
    switch (params[1]) {
        case 0: THD_const_detrend(n, y, NULL); break;
        case 1: THD_linear_detrend(n, y, NULL, NULL); break;
        case 2: THD_quadratic_detrend(n, y, NULL, NULL, NULL); break;
        case 3: THD_cubic_detrend(n, y); break;
    }
    for (int t = 0; t < n; t++) printf("%.9g\n", y[t]);
    mri_free(im);
    DSET_delete(ds);
    return 0;
}
