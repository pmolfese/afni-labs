#include "SUMA_suma.h"
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    static char FuncName[] = "surface_map";
    SUMA_STANDALONE_INIT;
    if (argc != 2) return 1;
    int status = 1;
    SUMA_SurfSpecFile spec = {0};
    SUMA_SurfaceObject *a = NULL, *b = NULL;
    if (!SUMA_AllocSpecFields(&spec)) return 1;
    if (!SUMA_Read_SpecFile(argv[1], &spec) || spec.N_Surfs != 2) goto done;
    if (strcmp(spec.LocalDomainParent[1], spec.SurfaceFile[0])) goto done;
    a = SUMA_Load_Spec_Surf(&spec, 0, NULL, 0);
    b = SUMA_Load_Spec_Surf(&spec, 1, NULL, 0);
    if (!a || !b || a->N_Node != b->N_Node || a->N_FaceSet != b->N_FaceSet) goto done;
    if (memcmp(a->FaceSetList, b->FaceSetList, 3*a->N_FaceSet*sizeof(int))) goto done;
    // The spec identifies the shared vertex domain. Compare with an XYZ search.
    int segment[] = {0, b->N_Node - 1};
    for (int v = 0; v < a->N_Node; v++) {
        float *p = a->NodeList + 3*v, *q = b->NodeList + 3*v;
        int ids[3];
        float dist[3] = {0};
        SUMA_Search_Min_Dist(p, b->NodeList, segment, 200.f, dist, ids);
        printf("%d %.6f %.6f %.6f %.6f %.6f %.6f %d\n",
               v, p[0], p[1], p[2], q[0], q[1], q[2], ids[0]);
    }
    status = 0;
done:
    if (b) SUMA_Free_Surface_Object(b);
    if (a) SUMA_Free_Surface_Object(a);
    SUMA_FreeSpecFields(&spec);
    return status;
}
