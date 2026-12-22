#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 5) {
        fprintf(stderr, "usage: sample_volume FILE I J K\n");
        return 1;
    }
    char *path = argv[1];
    float q[3];
    for (int a = 0; a < 3; a++) {
        char *end;
        q[a] = strtof(argv[a + 2], &end);
        if (end == argv[a + 2] || *end) return 1;
    }

    THD_3dim_dataset *ds = THD_open_dataset(path);
    if (!ISVALID_DSET(ds)) return 1;
    MRI_IMAGE *im = THD_extract_float_brick(0, ds);
    DSET_delete(ds);
    if (!im) return 1;

    int size[] = {im->nx, im->ny, im->nz}, lo[3];
    double f[3];
    for (int a = 0; a < 3; a++) {
        if (size[a] < 2 || !isfinite(q[a]) ||
            q[a] < 0 || q[a] > size[a] - 1) {
            mri_free(im);
            return 1;
        }
        lo[a] = MIN((int)floorf(q[a]), size[a] - 2);
        f[a] = q[a] - lo[a];
    }

    float nn, linear;
    GA_interp_NN(im, 1, q, q+1, q+2, &nn);
    GA_interp_linear(im, 1, q, q+1, q+2, &linear);

    // Inspect the same eight corners, i fastest.
    float *data = MRI_FLOAT_PTR(im);
    for (int n = 0; n < 8; n++) {
        int p[3];
        double w = 1.0;
        for (int a = 0; a < 3; a++) {
            int high = (n >> a) & 1;
            p[a] = lo[a] + high;
            w *= high ? f[a] : 1.0 - f[a];
        }
        size_t idx = p[0] + (size_t)im->nx *
            (p[1] + (size_t)im->ny * p[2]);
        printf("%d %d %d %.8f %.6f\n",
               p[0], p[1], p[2], w, data[idx]);
    }
    printf("Nearest %.6f\nLinear %.6f\n", nn, linear);
    mri_free(im);
    return 0;
}
