#include "SUMA_suma.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

// Each geometry needs its own registered sphere in matching node order.
static SUMA_SurfaceObject *resample(
    char *registration, char *geometry,
    SUMA_SurfaceObject *target, SUMA_MorphInfo **map) {
    SUMA_SurfaceObject *out = NULL;
    SUMA_SurfaceObject *sphere = SUMA_Load_Surface_Object(
        registration, SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_SurfaceObject *mesh = SUMA_Load_Surface_Object(
        geometry, SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    if (!sphere || !mesh || mesh->N_Node != sphere->N_Node ||
        mesh->N_FaceSet != sphere->N_FaceSet ||
        memcmp(mesh->FaceSetList, sphere->FaceSetList,
               3 * sizeof(int) * mesh->N_FaceSet)) goto done;

    if (!SUMA_SurfaceMetrics_eng(sphere, "EdgeList",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(mesh, "EdgeList",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(sphere, "MemberFace",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SetSphereParams(sphere, 0.1)) goto done;

    *map = SUMA_MapSurface(target, sphere, 0, NULL);
    if (*map) out = SUMA_morphToStd(mesh, *map, YUP);
done:
    if (sphere) SUMA_Free_Surface_Object(sphere);
    if (mesh) SUMA_Free_Surface_Object(mesh);
    return out;
}

int main(int argc, char **argv) {
    static char FuncName[] = "map_pair";
    SUMA_STANDALONE_INIT;
    if ((argc != 3 && argc != 4) || chdir(argv[1])) return 1;
    char *end;
    long ld = strtol(argv[2], &end, 10);
    if (*end || ld < 1 || ld > 256) return 1;
    SUMA_SurfaceObject *target = SUMA_CreateIcosahedron(
        100.f, (int)ld, NULL, "n", 0);
    if (!target) return 1;
    int status = 1;
    SUMA_MorphInfo *maps[2] = {NULL, NULL};
    SUMA_SurfaceObject *a = resample(
        "lh.sphere.reg.gii", "lh.smoothwm.gii", target, &maps[0]);
    SUMA_SurfaceObject *b = resample("std.141.lh.sphere.reg.gii",
        "std.141.lh.inflated.gii", target, &maps[1]);
    if (!a || !b) goto done;

    // Both outputs share standard IDs and connectivity.
    int first = 0, stop = target->N_Node;
    if (argc == 4) {
        long id = strtol(argv[3], &end, 10);
        if (end == argv[3] || *end || id < 0 || id >= stop) goto done;
        first = (int)id;
        stop = first + 1;
    }
    for (int id = first; id < stop; ++id) {
        printf("%d", id);
        for (int side = 0; side < 2; ++side) {
            int *ids = maps[side]->ClsNodes + 3*id;
            float *w = maps[side]->Weight + 3*id;
            float *p = (side ? b : a)->NodeList + 3*id;
            // Restore GIfTI file XYZ.
            printf(" %d %d %d %.8f %.8f %.8f %.7f %.7f %.7f",
                ids[0], ids[1], ids[2], w[0], w[1], w[2],
                -p[0], -p[1], p[2]);
        }
        putchar('\n');
    }
    status = 0;
done:
    if (a) SUMA_Free_Surface_Object(a);
    if (b) SUMA_Free_Surface_Object(b);
    for (int i = 0; i < 2; ++i)
        if (maps[i]) SUMA_Free_MorphInfo(maps[i]);
    SUMA_Free_Surface_Object(target);
    return status;
}
