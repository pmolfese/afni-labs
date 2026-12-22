#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    if (argc != 8 || (strcmp(argv[4], "ras") && strcmp(argv[4], "ijk"))) {
        fprintf(stderr, "usage: deoblique INPUT REFIT WARP ras|ijk I J K\n");
        return 1;
    }
    int hold_ras = !strcmp(argv[4], "ras");
    THD_dfvec3 source, target;
    for (int a = 0; a < 3; ++a) {
        char *end;
        long v = strtol(argv[5+a], &end, 10);
        if (end == argv[5+a] || *end || v < 0 || v >= 193) return 1;
        source.xyz[a] = v;
    }

    for (int f = 1; f <= 3; ++f) {
        THD_3dim_dataset *ds = THD_open_dataset(argv[f]);
        if (!ISVALID_DSET(ds)) return 1;
        THD_dmat33 m;
        THD_dfvec3 t, q = source;
        THD_dicom_real_xform(ds, &m, &t);
        // Keep the target in DICOM until printing.
        if (f == 1) target = DMATVEC_ADD(m, source, t);
        else if (hold_ras) {
            THD_dmat33 inv = DMAT_INV(m);
            q = VECSUB_DMAT(inv, target, t);
        }

        int i = floor(q.xyz[0] + 0.5);
        int j = floor(q.xyz[1] + 0.5);
        int k = floor(q.xyz[2] + 0.5);
        int nx = DSET_NX(ds), ny = DSET_NY(ds);
        if (i < 0 || i >= nx || j < 0 || j >= ny ||
            k < 0 || k >= DSET_NZ(ds)) {
            printf("%s outside\n", argv[f]);
            DSET_delete(ds);
            continue;
        }

        DSET_load(ds);
        if (!DSET_LOADED(ds)) { DSET_delete(ds); return 1; }
        int offset = i + nx * (j + ny * k);
        float value = THD_get_voxel(ds, offset, 0);
        LOAD_DFVEC3(q, i, j, k);
        THD_dfvec3 p = DMATVEC_ADD(m, q, t);
        printf("%s %d %d %d RAS %.6f %.6f %.6f value %g\n",
               argv[f], i, j, k, -p.xyz[0], -p.xyz[1], p.xyz[2], value);
        DSET_delete(ds);
    }
    return 0;
}
