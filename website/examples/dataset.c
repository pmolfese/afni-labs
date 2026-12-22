#include "mrilib.h"
#include <stdio.h>

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    THD_3dim_dataset *dset = THD_open_dataset(argv[1]);
    if (!ISVALID_DSET(dset)) return 1;
    DSET_load(dset);
    if (!DSET_LOADED(dset)) {
        DSET_delete(dset);
        return 1;
    }
    printf("%d bricks, %d rows\n", DSET_NVALS(dset), DSET_NVOX(dset));
    for (int iv = 0; iv < DSET_NVALS(dset); ++iv) {
        MRI_IMAGE *brick = THD_extract_float_brick(iv, dset);
        if (!brick) {
            DSET_delete(dset);
            return 1;
        }
        printf("%s %.6f\n", DSET_BRICK_LABEL(dset, iv), MRI_FLOAT_PTR(brick)[0]);
        mri_free(brick);
    }
    DSET_delete(dset);
    return 0;
}
