#include "SUMA_suma.h"
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    static char FuncName[] = "cortical_map";
    SUMA_STANDALONE_INIT;
    if (argc != 3) return 1;
    SUMA_SurfSpecFile spec = {0};
    SUMA_SurfaceObject *a = NULL, *b = NULL;
    SUMA_DSET *ds = NULL;
    SUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;
    int src = -1, dst = -1, status = 1;
    if (!SUMA_AllocSpecFields(&spec)) return 1;
    if (!SUMA_Read_SpecFile(argv[1], &spec)) goto done;
    for (int i = 0; i < spec.N_Surfs; i++) {
        if (!strcmp(spec.State[i], "std.smoothwm")) src = i;
        if (!strcmp(spec.State[i], "std.inflated")) dst = i;
    }
    if (src < 0 || dst < 0 ||
        strcmp(spec.LocalDomainParent[dst], spec.SurfaceFile[src])) goto done;
    a = SUMA_Load_Spec_Surf(&spec, src, NULL, 0);
    b = SUMA_Load_Spec_Surf(&spec, dst, NULL, 0);
    if (!a || !b || a->N_Node != b->N_Node ||
        a->N_FaceSet != b->N_FaceSet ||
        memcmp(a->FaceSetList, b->FaceSetList, 3*a->N_FaceSet*sizeof(int))) goto done;

    ds = SUMA_LoadDset_s(argv[2], &fmt, 0);
    if (!ds || SDSET_VECNUM(ds) != 1 || SDSET_VECLEN(ds) != a->N_Node) goto done;
    for (int v = 0; v < a->N_Node; v++) {
        int row = SUMA_GetNodeRow_FromNodeIndex_s(ds, v, a->N_Node - 1);
        if (row < 0) goto done;
        float *p = a->NodeList + 3*v, *q = b->NodeList + 3*v;
        // These GIfTI files use opposite X and Y signs to SUMA's internal XYZ.
        printf("%d %d %.9g %.9g %.9g %.9g %.9g %.9g %.9g\n",
               v, row, SUMA_GetDsetValInCol2(ds, 0, row),
               -p[0], -p[1], p[2], -q[0], -q[1], q[2]);
    }
    status = 0;
done:
    if (ds) SUMA_FreeDset(ds);
    if (b) SUMA_Free_Surface_Object(b);
    if (a) SUMA_Free_Surface_Object(a);
    SUMA_FreeSpecFields(&spec);
    return status;
}
