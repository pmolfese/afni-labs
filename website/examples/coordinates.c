#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    if ((argc != 6 && argc != 7) ||
        (argc == 7 && strcmp(argv[6], "dicom") && strcmp(argv[6], "ras"))) {
        fprintf(stderr, "usage: coordinates FILE+orig.HEAD A B C real|card|PITCH_DEG [dicom|ras]\n");
        return 1;
    }
    double pitch = 0;
    if (strcmp(argv[5], "real") && strcmp(argv[5], "card")) {
        char *end;
        pitch = strtod(argv[5], &end);
        if (end == argv[5] || *end || !isfinite(pitch) || fabs(pitch) > 40) {
            fprintf(stderr, "Expected real, card or pitch in [-40, 40] degrees\n");
            return 1;
        }
    }
    THD_3dim_dataset *ds = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(ds)) return 1;
    int size[] = {DSET_NX(ds), DSET_NY(ds), DSET_NZ(ds)};
    THD_dmat33 m;
    THD_dfvec3 shift;
    if (!strcmp(argv[5], "real")) {
        if (!ISVALID_MAT44(ds->daxes->ijk_to_dicom_real)) {
            DSET_delete(ds);
            return 1;
        }
        THD_dicom_real_xform(ds, &m, &shift);
    } else {
        THD_dicom_card_xform(ds, &m, &shift);
    }
    DSET_delete(ds);
    if (argc == 7) {
        THD_dfvec3 point;
        for (int n = 0; n < 3; n++) {
            char *end;
            double v = strtod(argv[n + 2], &end);
            if (end == argv[n + 2] || *end || !isfinite(v)) return 1;
            point.xyz[n] = n < 2 && !strcmp(argv[6], "ras") ? -v : v;
        }
        // Undo any extra pitch before applying the inverse header transform.
        double rad = pitch * acos(-1.0) / 180.0;
        double y = point.xyz[1], z = point.xyz[2];
        point.xyz[1] = cos(rad)*y - sin(rad)*z;
        point.xyz[2] = sin(rad)*y + cos(rad)*z;
        if (DMAT_DET(m) == 0) return 1;
        THD_dmat33 inv = DMAT_INV(m);
        THD_dfvec3 q = VECSUB_DMAT(inv, point, shift);
        int voxel[3];
        for (int n = 0; n < 3; n++) {
            double index = floor(q.xyz[n] + 0.5);
            if (!(index >= 0 && index < size[n])) {
                fprintf(stderr, "Outside volume\n");
                return 1;
            }
            voxel[n] = (int)index;
        }
        printf("Fractional %.6f %.6f %.6f\n", q.xyz[0], q.xyz[1], q.xyz[2]);
        printf("IJK %d %d %d\n", voxel[0], voxel[1], voxel[2]);
        return 0;
    }
    int ijk[3];
    for (int n = 0; n < 3; n++) {
        char *end;
        long index = strtol(argv[n + 2], &end, 10);
        if (end == argv[n + 2] || *end || index < 0 || index >= size[n]) {
            fprintf(stderr, "Expected an in-bounds voxel index\n");
            return 1;
        }
        ijk[n] = index;
    }
    double xyz[3];
    for (int r = 0; r < 3; r++) {
        xyz[r] = shift.xyz[r];
        for (int c = 0; c < 3; c++)
            xyz[r] += m.mat[r][c] * ijk[c];
    }
    if (pitch != 0) {
        // The DICOM origin is the center of this teaching volume.
        double rad = pitch * acos(-1.0) / 180.0;
        double y = xyz[1], z = xyz[2];
        xyz[1] = cos(rad)*y + sin(rad)*z;
        xyz[2] = cos(rad)*z - sin(rad)*y;
    }
    printf("DICOM %.6f %.6f %.6f\n", xyz[0], xyz[1], xyz[2]);
    printf("RAS %.6f %.6f %.6f\n", -xyz[0], -xyz[1], xyz[2]);
    return 0;
}
