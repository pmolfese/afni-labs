#include "mrilib.h"
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "usage: obliquity I J K\n");
        return 1;
    }
    int ijk[3];
    for (int a = 0; a < 3; ++a) {
        char *end;
        long v = strtol(argv[a+1], &end, 10);
        if (end == argv[a+1] || *end || v < 0 || v >= 193) return 1;
        ijk[a] = (int)v;
    }

    char *paths[] = {"fixtures/tilt+orig.HEAD",
                     "fixtures/tilt.nii.gz"};
    for (int f = 0; f < 2; ++f) {
        THD_3dim_dataset *ds = THD_open_dataset(paths[f]);
        if (!ISVALID_DSET(ds)) return 1;
        if (!ISVALID_MAT44(ds->daxes->ijk_to_dicom_real)) {
            DSET_delete(ds);
            return 1;
        }

        float angle = THD_compute_oblique_angle(
            ds->daxes->ijk_to_dicom_real, 0);
        THD_dmat33 m[2];
        THD_dfvec3 t[2];
        THD_dicom_card_xform(ds, &m[0], &t[0]);
        THD_dicom_real_xform(ds, &m[1], &t[1]);
        DSET_delete(ds);

        printf("%s %.4f deg\n", paths[f], angle);
        for (int a = 0; a < 2; ++a) {
            THD_dfvec3 q;
            LOAD_DFVEC3(q, ijk[0], ijk[1], ijk[2]);
            THD_dfvec3 p = DMATVEC_ADD(m[a], q, t[a]);
            // AFNI DICOM to RAS
            printf("%s RAS %.6f %.6f %.6f\n",
                   a ? "Real" : "Card",
                   -p.xyz[0], -p.xyz[1], p.xyz[2]);
        }
    }
    return 0;
}
