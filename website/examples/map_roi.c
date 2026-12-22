#include "SUMA_suma.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// SUMA_MapSurface takes the destination first.
static SUMA_M2M_STRUCT *make_map(
    SUMA_SurfaceObject *target, SUMA_SurfaceObject *source) {
    if (!SUMA_SurfaceMetrics_eng(source, "EdgeList",
            NULL, 0, SUMAg_CF->DsetList) ||
        !SUMA_SurfaceMetrics_eng(source, "MemberFace",
            NULL, 0, SUMAg_CF->DsetList)) return NULL;
    SUMA_MorphInfo *map = SUMA_MapSurface(target, source, 0, NULL);
    if (!map) return NULL;
    SUMA_M2M_STRUCT *lookup = SUMA_MorphInfo2M2M(map);
    SUMA_Free_MorphInfo(map);
    return lookup;
}

// SUMA puts the largest weight first. For a continuous signal,
// combine all three values and normalize the floating-point weights.
static float sample_node(SUMA_M2M_STRUCT *map, int i,
                         const float *field, int barycentric) {
    int *nodes = map->M2ne_M1n[i];
    double *weights = map->M2we_M1n[i];
    if (!barycentric) return field[nodes[0]];
    double value = 0, sum = 0;
    for (int k = 0; k < 3; ++k) {
        value += weights[k] * field[nodes[k]];
        sum += weights[k];
    }
    return (float)(value / sum);
}

// Each call builds both maps for this direction. Slot zero holds the
// largest-weight source node. A null input requests the browser lookups.
static int transfer(SUMA_SurfaceObject *source, SUMA_SurfaceObject *target,
                    int ld, int barycentric, const float *roi, float *output) {
    SUMA_SurfaceObject *grid = SUMA_CreateIcosahedron(
        100.f, ld, NULL, "n", 0);
    SUMA_M2M_STRUCT *to_std = NULL, *from_std = NULL;
    float *standard = NULL;
    float center[3] = {0.f, 0.f, 0.f};
    int ok = 0;
    if (!grid) return 0;

    to_std = make_map(grid, source);
    if (!to_std || !SUMA_ProjectToSphere(grid, center, 100.f)) goto done;
    from_std = make_map(target, grid);
    if (!from_std) goto done;
    if (!roi) {
        for (int i = 0; i < grid->N_Node; ++i)
            printf("%d\n", to_std->M2ne_M1n[i][0]);
        for (int i = 0; i < target->N_Node; ++i)
            printf("%d\n", from_std->M2ne_M1n[i][0]);
    } else {
        standard = calloc(grid->N_Node, sizeof(float));
        if (!standard) goto done;
        for (int i = 0; i < grid->N_Node; ++i)
            standard[i] = sample_node(to_std, i, roi, barycentric);
        for (int i = 0; i < target->N_Node; ++i)
            output[i] = sample_node(from_std, i, standard, barycentric);
    }
    ok = 1;
done:
    free(standard);
    if (to_std) SUMA_FreeM2M(to_std);
    if (from_std) SUMA_FreeM2M(from_std);
    SUMA_Free_Surface_Object(grid);
    return ok;
}

static void report(int n, const float *original,
                   const float *returned, double threshold) {
    int kept = 0, missed = 0, added = 0;
    for (int i = 0; i < n; ++i) {
        if (original[i] && returned[i] >= threshold) ++kept;
        else if (original[i]) ++missed;
        else if (returned[i] >= threshold) ++added;
    }
    if (!kept && !missed) {
        fprintf(stderr, "Empty ROI\n");
        return;
    }
    double recovery = 100.0 * kept / (kept + missed);
    double dice = 2.0 * kept / (2.0 * kept + missed + added);
    fprintf(stderr, "Recovered %d, missed %d, added %d. Recovery %.1f%%, Dice %.3f\n",
            kept, missed, added, recovery, dice);
}

int main(int argc, char **argv) {
    static char FuncName[] = "map_roi";
    SUMA_STANDALONE_INIT;
    int ld = 60, barycentric = 0, round_trip = 0, lookup = 0;
    double threshold = 0.5;
    if (argc < 3) return 1;
    for (int i = 3; i < argc; ++i) {
        char *end;
        if (!strcmp(argv[i], "--ld") && i+1 < argc) {
            long depth = strtol(argv[++i], &end, 10);
            if (*end || depth < 1 || depth > 256) return 1;
            ld = (int)depth;
        } else if (!strcmp(argv[i], "--threshold") && i+1 < argc) {
            threshold = strtod(argv[++i], &end);
            if (*end || !(threshold > 0 && threshold <= 1)) return 1;
        } else if (!strcmp(argv[i], "--barycentric")) barycentric = 1;
        else if (!strcmp(argv[i], "--round-trip")) round_trip = 1;
        else if (!strcmp(argv[i], "--lookup")) lookup = 1;
        else return 1;
    }
    if (lookup && (round_trip || barycentric)) return 1;

    // Same hemisphere and atlas, independent native vertex orders.
    SUMA_SurfaceObject *a = SUMA_Load_Surface_Object(
        argv[1], SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    SUMA_SurfaceObject *b = SUMA_Load_Surface_Object(
        argv[2], SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED, NULL);
    float *roi_a = NULL, *roi_b = NULL, *returned = NULL;
    int status = 1;
    if (!a || !b || !SUMA_SetSphereParams(a, 0.1) ||
        !SUMA_SetSphereParams(b, 0.1)) goto done;
    if (lookup) {
        status = !transfer(a, b, ld, barycentric, NULL, NULL);
        goto done;
    }
    roi_a = calloc(a->N_Node, sizeof(float));
    roi_b = calloc(b->N_Node, sizeof(float));
    if (!roi_a || !roi_b) goto done;
    // Read zero-based native A IDs, one per line.
    char line[64], *end;
    while (fgets(line, sizeof line, stdin)) {
        long id = strtol(line, &end, 10);
        if (end == line || id < 0 || id >= a->N_Node ||
            end[strspn(end, " \t\r\n")]) goto done;
        roi_a[id] = 1;
    }
    if (ferror(stdin) || !transfer(a, b, ld, barycentric, roi_a, roi_b)) goto done;
    if (round_trip) {
        // Keep fractional values at B. Threshold only the final output.
        returned = calloc(a->N_Node, sizeof(float));
        if (!returned || !transfer(b, a, ld, barycentric, roi_b, returned)) goto done;
        report(a->N_Node, roi_a, returned, threshold);
        for (int i = 0; i < a->N_Node; ++i)
            if (returned[i] >= threshold) printf("%d\n", i);
    } else {
        for (int i = 0; i < b->N_Node; ++i)
            if (roi_b[i] >= threshold) printf("%d\n", i);
    }
    status = 0;
done:
    free(roi_a);
    free(roi_b);
    free(returned);
    if (a) SUMA_Free_Surface_Object(a);
    if (b) SUMA_Free_Surface_Object(b);
    return status;
}
