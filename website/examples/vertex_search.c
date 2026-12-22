#include "SUMA_suma.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    static char FuncName[] = "vertex_search";
    SUMA_STANDALONE_INIT;
    if (argc != 4 && argc != 5) return 1;
    int rings = !strcmp(argv[2], "rings");
    char *end;
    long limit = strtol(argv[3], &end, 10);
    if (*end || limit < 1 || limit > (rings ? 10 : 100)) return 1;
    if (!rings && strcmp(argv[2], "mm")) return 1;
    SUMA_SurfaceObject *so = SUMA_Load_Surface_Object(
        argv[1], SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    if (!so) return 1;
    int status = 1;
    long first = 0, stop = so->N_Node;
    if (argc == 5) {
        first = strtol(argv[4], &end, 10);
        if (end == argv[4] || *end || first < 0 || first >= stop) goto done;
        stop = first + 1;
    }
    if (!SUMA_SurfaceMetrics_eng(so, "EdgeList", NULL, 0, SUMAg_CF->DsetList)) goto done;
    for (int seed = first; seed < stop; seed++) {
        printf("%d", seed);
        if (rings) {
            byte *mask = SUMA_NodeNeighborMask(so, seed, (int)limit, NULL);
            if (!mask) goto done;
            for (int i = 0; i < so->N_Node; i++)
                if (i == seed || mask[i]) printf(" %d", i);
            SUMA_free(mask);
        } else {
            SUMA_GET_OFFSET_STRUCT *off = SUMA_Initialize_getoffsets(so->N_Node);
            if (!off) goto done;
            if (!SUMA_getoffsets2(seed, so, limit, off, NULL, 0)) {
                SUMA_Free_getoffsets(off);
                goto done;
            }
            for (int i = 0; i < so->N_Node; i++)
                if (off->LayerVect[i] >= 0 && off->OffVect[i] <= limit) printf(" %d", i);
            SUMA_Free_getoffsets(off);
        }
        putchar('\n');
    }
    status = 0;
done:
    SUMA_Free_Surface_Object(so);
    return status;
}
