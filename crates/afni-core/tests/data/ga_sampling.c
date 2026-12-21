// Live oracle for tests/sampling_conformance.rs. Link against the local AFNI build.
#include "mrilib.h"
#include <math.h>
#include <stdint.h>
#include <stdio.h>

static float points[3][33000];
static float nn[33000], linear[33000];
static uint32_t seed = 9357;

static void check(int nx, int ny, int nz) {
    MRI_IMAGE *im = mri_new_vol(nx, ny, nz, MRI_float);
    int dims[] = {nx, ny, nz};
    for (int n = 0; n < nx*ny*nz; n++)
        MRI_FLOAT_PTR(im)[n] = (73*n % 251) - 125;

    // Probe each axis on and immediately around the two AFNI cutoffs and ties.
    int count = 0;
    for (int a = 0; a < 3; a++) {
        float hi = dims[a] - 0.501f;
        float limits[] = {-0.5f, -0.499f, 0, 0.5f, 1.5f, dims[a]-1.0f, hi, dims[a]-0.5f};
        for (int m = 0; m < 8; m++) {
            float v = limits[m];
            for (int side = -1; side <= 1; side++) {
                for (int b = 0; b < 3; b++) points[b][count] = 0.25f;
                points[a][count++] = side ? nextafterf(v, side * INFINITY) : v;
            }
        }
    }
    for (int n = 0; n < 32768; n++, count++) {
        for (int a = 0; a < 3; a++) {
            seed = 1664525u*seed + 1013904223u;
            points[a][count] = ((seed >> 8) / 16777216.0f) * (dims[a] + 0.25f) - 0.625f;
        }
    }
    GA_set_outval(-999.0f);
    GA_interp_NN(im, count, points[0], points[1], points[2], nn);
    GA_interp_linear(im, count, points[0], points[1], points[2], linear);
    for (int n = 0; n < count; n++) {
        float row[] = {nx, ny, nz, points[0][n], points[1][n], points[2][n], nn[n], linear[n]};
        fwrite(row, sizeof(float), 8, stdout);
    }
    mri_free(im);
}

int main(void) {
    check(7, 5, 3);
    check(4, 6, 1);
    return ferror(stdout);
}
