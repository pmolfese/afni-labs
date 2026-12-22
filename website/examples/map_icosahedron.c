#include "SUMA_suma.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int main(int argc, char **argv) {
    static char FuncName[] = "map_icosahedron";
    SUMA_STANDALONE_INIT;
    int labels = argc > 3 && !strcmp(argv[3], "--labels");
    int first_arg = 3 + labels;
    if (argc < first_arg || argc > first_arg + 1 || chdir(argv[1])) return 1;
    char *end;
    long ld = strtol(argv[2], &end, 10);
    if (*end || ld < 1 || ld > 256) return 1;
    int status = 1;
    SUMA_SurfaceObject *target = NULL, *out = NULL;
    SUMA_MorphInfo *map = NULL;
    SUMA_M2M_STRUCT *m2m = NULL;
    SUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;
    SUMA_DSET *mapped = NULL;
    SUMA_SurfaceObject *sphere = SUMA_Load_Surface_Object(
        "lh.sphere.reg.gii", SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_SurfaceObject *wm = SUMA_Load_Surface_Object(
        "lh.smoothwm.gii", SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_DSET *data = SUMA_LoadDset_s(
        labels ? "lh.aparc.a2009s.annot.niml.dset" : "lh.thickness.gii.dset", &fmt, 0);
    if (!sphere || !wm || !data || sphere->N_Node != wm->N_Node ||
        SDSET_VECLEN(data) != wm->N_Node) goto done;
    if (!SUMA_SurfaceMetrics_eng(sphere, "EdgeList", NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(wm, "EdgeList", NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(sphere, "MemberFace", NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SetSphereParams(sphere, 0.1)) goto done;

    // This fixture has a registered sphere of radius 100 mm.
    target = SUMA_CreateIcosahedron(100.f, (int)ld, NULL, "n", 0);
    if (!target) goto done;
    map = SUMA_MapSurface(target, sphere, 0, NULL);
    if (!map) goto done;
    out = SUMA_morphToStd(wm, map, YUP);
    m2m = SUMA_MorphInfo2M2M(map);
    if (!out || !m2m) goto done;
    mapped = SUMA_morphDsetToStd(data, m2m, labels);
    if (!mapped) goto done;
    int first = 0, stop = target->N_Node;
    if (argc > first_arg) {
        long id = strtol(argv[first_arg], &end, 10);
        if (end == argv[first_arg] || *end || id < 0 || id >= stop) goto done;
        first = (int)id;
        stop = first + 1;
    }
    for (int v = first; v < stop; ++v) {
        int *ids = map->ClsNodes + 3*v;
        float *w = map->Weight + 3*v;
        float *p = out->NodeList + 3*v;
        int row = SUMA_GetNodeRow_FromNodeIndex_s(mapped, v, target->N_Node-1);
        if (row < 0) goto done;
        // Return to the input GIfTI file frame for the XYZ comparison.
        printf("%d %d %d %d %.8f %.8f %.8f %.7f %.7f %.7f",
               v, ids[0], ids[1], ids[2], w[0], w[1], w[2],
               -p[0], -p[1], p[2]);
        double value = SUMA_GetDsetValInCol2(mapped, 0, row);
        if (labels) {
            printf(" %d %d", (int)value, m2m->M2ne_M1n[v][0]);
            for (int k = 0; k < 3; ++k) {
                int src = SUMA_GetNodeRow_FromNodeIndex_s(data, ids[k], wm->N_Node-1);
                if (src < 0) goto done;
                printf(" %d", (int)SUMA_GetDsetValInCol2(data, 0, src));
            }
            putchar('\n');
        } else printf(" %.7f\n", value);
    }
    status = 0;
done:
    if (mapped) SUMA_FreeDset(mapped);
    if (data) SUMA_FreeDset(data);
    if (m2m) SUMA_FreeM2M(m2m);
    if (out) SUMA_Free_Surface_Object(out);
    if (map) SUMA_Free_MorphInfo(map);
    if (target) SUMA_Free_Surface_Object(target);
    if (sphere) SUMA_Free_Surface_Object(sphere);
    if (wm) SUMA_Free_Surface_Object(wm);
    return status;
}
