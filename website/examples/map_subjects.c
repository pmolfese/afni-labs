#include "SUMA_suma.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <fcntl.h>

static int map_subject(int subject, SUMA_SurfaceObject *target,
                       char *state, int selected) {
    int status = 1;
    SUMA_SurfaceObject *out = NULL;
    SUMA_MorphInfo *map = NULL;
    SUMA_M2M_STRUCT *m2m = NULL;
    SUMA_DSET *depth = NULL, *keys = NULL;
    SUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;
    SUMA_SurfaceObject *sphere = SUMA_Load_Surface_Object(
        state, SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_SurfaceObject *wm = SUMA_Load_Surface_Object(
        "lh.smoothwm.gii", SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_DSET *sulc = SUMA_LoadDset_s("lh.sulc.gii.dset", &fmt, 0);
    fmt = SUMA_NO_DSET_FORMAT;
    SUMA_DSET *annot = SUMA_LoadDset_s(
        "lh.aparc.a2009s.annot.niml.dset", &fmt, 0);
    if (!sphere || !wm || !sulc || !annot ||
        wm->N_Node != sphere->N_Node ||
        wm->N_FaceSet != sphere->N_FaceSet ||
        memcmp(wm->FaceSetList, sphere->FaceSetList,
               3 * sizeof(int) * wm->N_FaceSet) ||
        SDSET_VECLEN(sulc) != wm->N_Node ||
        SDSET_VECLEN(annot) != wm->N_Node) goto done;
    if (!SUMA_SurfaceMetrics_eng(sphere, "EdgeList",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(wm, "EdgeList",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(sphere, "MemberFace",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SetSphereParams(sphere, 0.1)) goto done;

    // Each map indexes only this subject's native vertices.
    map = SUMA_MapSurface(target, sphere, 0, NULL);
    if (!map) goto done;
    out = SUMA_morphToStd(wm, map, YUP);
    m2m = SUMA_MorphInfo2M2M(map);
    if (!out || !m2m) goto done;
    depth = SUMA_morphDsetToStd(sulc, m2m, 0);
    keys = SUMA_morphDsetToStd(annot, m2m, 1);
    if (!depth || !keys) goto done;

    for (int id = 0; id < target->N_Node; ++id) {
        if (selected >= 0 && selected != id) continue;
        int last = target->N_Node - 1;
        int r = SUMA_GetNodeRow_FromNodeIndex_s(depth, id, last);
        int k = SUMA_GetNodeRow_FromNodeIndex_s(keys, id, last);
        if (r < 0 || k < 0) goto done;
        int *a = map->ClsNodes + 3*id;
        float *w = map->Weight + 3*id, *p = out->NodeList + 3*id;
        // Print coordinates in the GIfTI file frame.
        printf("%d %d %d %d %d %.8f %.8f %.8f %.7f %.7f %.7f %.7f %d\n",
            subject, id, a[0], a[1], a[2], w[0], w[1], w[2],
            -p[0], -p[1], p[2], SUMA_GetDsetValInCol2(depth, 0, r),
            (int)SUMA_GetDsetValInCol2(keys, 0, k));
    }
    status = 0;
done:
    if (depth) SUMA_FreeDset(depth);
    if (keys) SUMA_FreeDset(keys);
    if (sulc) SUMA_FreeDset(sulc);
    if (annot) SUMA_FreeDset(annot);
    if (m2m) SUMA_FreeM2M(m2m);
    if (out) SUMA_Free_Surface_Object(out);
    if (map) SUMA_Free_MorphInfo(map);
    if (sphere) SUMA_Free_Surface_Object(sphere);
    if (wm) SUMA_Free_Surface_Object(wm);
    return status;
}

int main(int argc, char **argv) {
    static char FuncName[] = "map_subjects";
    SUMA_STANDALONE_INIT;
    if (argc != 4 && argc != 5) return 1;
    char *state = "lh.sphere.reg.gii";
    if (!strcmp(argv[3], "sphere")) state = "lh.sphere.gii";
    else if (strcmp(argv[3], "sphere.reg")) return 1;
    char *end;
    long id = argc == 5 ? strtol(argv[4], &end, 10) : -1;
    if (argc == 5 && (end == argv[4] || *end || id < 0 || id >= 36002))
        return 1;

    // One LD 60 target for both left hemispheres.
    SUMA_SurfaceObject *target = SUMA_CreateIcosahedron(
        100.f, 60, NULL, "n", 0);
    if (!target) return 1;
    int cwd = open(".", O_RDONLY), status = 1;
    if (cwd < 0) goto done;
    for (int side = 0; side < 2; ++side) {
        if (chdir(argv[side+1])) goto done;
        int failed = map_subject(side, target, state, (int)id);
        if (fchdir(cwd) || failed) goto done;
    }
    status = 0;
done:
    if (cwd >= 0) close(cwd);
    SUMA_Free_Surface_Object(target);
    return status;
}
