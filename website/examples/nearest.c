#include "SUMA_suma.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    static char FuncName[] = "nearest";
    SUMA_STANDALONE_INIT;
    if (argc != 5) return 1;
    float point[3];
    for (int i = 0; i < 3; i++) {
        char *end;
        point[i] = strtof(argv[i+2], &end);
        if (end == argv[i+2] || *end || !isfinite(point[i]) || fabsf(point[i]) > 60)
            return 1;
    }
    SUMA_SurfaceObject *mesh = SUMA_Load_Surface_Object(
        argv[1], SUMA_FREE_SURFER, SUMA_ASCII, NULL);
    if (!mesh) return 1;
    int seg[] = {0, mesh->N_Node - 1}, ids[3];
    float distance[3] = {0};
    // 200 covers every coordinate difference on this icosahedron.
    SUMA_Search_Min_Dist(point, mesh->NodeList, seg, 200.f, distance, ids);
    SUMA_Free_Surface_Object(mesh);
    if (ids[0] < 0) return 1;
    printf("%d %.6f\n", ids[0], distance[0]);
    return 0;
}
