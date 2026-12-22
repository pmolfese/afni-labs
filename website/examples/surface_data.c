#include "SUMA_suma.h"
#include <stdio.h>

int main(int argc, char **argv) {
    static char FuncName[] = "surface_data";
    SUMA_STANDALONE_INIT;
    if (argc != 3) return 1;
    SUMA_SurfaceObject *mesh = SUMA_Load_Surface_Object(
        argv[1], SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    if (!mesh) return 1;
    SUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;
    SUMA_DSET *ds = SUMA_LoadDset_s(argv[2], &fmt, 0);
    if (!ds) { SUMA_Free_Surface_Object(mesh); return 1; }
    int n = mesh->N_Node;
    printf("%d %d %d %d\n", n, mesh->N_FaceSet, SDSET_VECLEN(ds), SDSET_VECNUM(ds));
    for (int v = 0; v < n; v++) {
        // The underlying lookup takes the maximum valid index.
        int row = SUMA_GetNodeRow_FromNodeIndex_s(ds, v, n - 1);
        printf("%d %d", v, row);
        if (row >= 0) {
            for (int col = 0; col < SDSET_VECNUM(ds); col++)
                printf(" %.6f", SUMA_GetDsetValInCol2(ds, col, row));
        }
        putchar('\n');
    }
    SUMA_FreeDset(ds);
    SUMA_Free_Surface_Object(mesh);
    return 0;
}
