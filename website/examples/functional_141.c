#include "SUMA_suma.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    static char FuncName[] = "functional_141";
    SUMA_STANDALONE_INIT;
    float ras[3];
    const int override_ras = argc > 1 && !strcmp(argv[1], "--center");
    if (override_ras) {
        if (argc < 6) return 1;
        for (int k = 0; k < 3; ++k) {
            char *end;
            ras[k] = strtof(argv[2+k], &end);
            if (end == argv[2+k] || *end || !isfinite(ras[k])) return 1;
        }
        argv += 4;
        argc -= 4;
    }
    if (argc != 2 && argc != 3) return 1;
    SUMA_SurfaceObject *sphere = SUMA_Load_Surface_Object(
        argv[1], SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_SurfaceObject *starter = SUMA_Load_Surface_Object(
        "fixtures/SUMA/starter.lh.smoothwm.gii", SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    if (!sphere || !starter || sphere->N_Node != starter->N_Node ||
        sphere->N_FaceSet != starter->N_FaceSet ||
        memcmp(sphere->FaceSetList, starter->FaceSetList,
               3 * sphere->N_FaceSet * sizeof(int))) return 1;

    // 1. Build LD 141 and place its vertices on the starter cortex.
    if (!SUMA_SurfaceMetrics_eng(sphere, "EdgeList", NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(sphere, "MemberFace", NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(starter, "EdgeList", NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SetSphereParams(sphere, 0.1)) return 1;
    // SUMA stores the fitted center in DICOM. Convert a RAS override.
    float *center = sphere->SphereCenter;
    if (override_ras) {
        center[0] = -ras[0];
        center[1] = -ras[1];
        center[2] =  ras[2];
    }
    fprintf(stderr, "center_ras %.17g %.17g %.17g\n",
            -center[0], -center[1], center[2]);
    SUMA_SurfaceObject *grid = SUMA_CreateIcosahedron(100.f, 141, NULL, "n", 0);
    if (!grid) return 1;
    SUMA_MorphInfo *map = SUMA_MapSurface(grid, sphere, 0, NULL);
    if (!map) return 1;
    SUMA_SurfaceObject *mesh = SUMA_morphToStd(starter, map, YUP);

    // 2. Copy parcel keys or interpolate continuous values.
    const int parcels = argc == 3;
    char *path = parcels ? argv[2] : "../apps/sumaru/testing/ISC_lh_theta_neg.niml.dset";
    SUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;
    SUMA_DSET *data = SUMA_LoadDset_s(path, &fmt, 0);
    SUMA_M2M_STRUCT *rows = SUMA_MorphInfo2M2M(map);
    if (!mesh || !data || !rows || SDSET_VECLEN(data) != starter->N_Node) return 1;
    SUMA_DSET *mapped = parcels
        ? SUMA_morphDsetToStd(data, rows, 1)
        : SUMA_morphDsetToStd(data, rows, 0);
    if (!mapped || SDSET_VECNUM(mapped) != SDSET_VECNUM(data)) return 1;

    for (int id = 0; id < mesh->N_Node; ++id) {
        float *p = mesh->NodeList + 3*id;
        int row = SUMA_GetNodeRow_FromNodeIndex_s(mapped, id, mesh->N_Node-1);
        if (row < 0) return 1;
        if (parcels) {
            int *nodes = map->ClsNodes + 3*id;
            float *w = map->Weight + 3*id;
            printf("%d %d %d %d %d %d %.9g %.9g %.9g\n",
                   id, rows->M2ne_M1n[id][0], (int)SUMA_GetDsetValInCol2(mapped, 0, row),
                   nodes[0], nodes[1], nodes[2], w[0], w[1], w[2]);
            continue;
        }
        // Convert SUMA XYZ to the input GIfTI frame.
        printf("%d %.8f %.8f %.8f", id, -p[0], -p[1], p[2]);
        for (int col = 0; col < SDSET_VECNUM(mapped); ++col) {
            printf(" %.10f", (double)SUMA_GetDsetValInCol2(mapped, col, row));
        }
        putchar('\n');
    }
    SUMA_FreeDset(mapped);
    SUMA_FreeDset(data);
    SUMA_FreeM2M(rows);
    SUMA_Free_MorphInfo(map);
    SUMA_Free_Surface_Object(mesh);
    SUMA_Free_Surface_Object(grid);
    SUMA_Free_Surface_Object(starter);
    SUMA_Free_Surface_Object(sphere);
    return 0;
}
