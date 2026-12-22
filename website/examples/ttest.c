#include "mrilib.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv) {
    if (argc != 3) return 1;
    char *end;
    float df = strtof(argv[1], &end);
    if (*end || !isfinite(df) || df <= 0) return 1;
    float t = strtof(argv[2], &end);
    if (end == argv[2] || *end || !isfinite(t)) return 1;
    float aux[] = {df};
    float p = THD_stat_to_pval(t, FUNC_TT_TYPE, aux);
    float cutoff = THD_pval_to_stat(0.01f, FUNC_TT_TYPE, aux);
    printf("%.12f %.8f\n", p, cutoff);
    return 0;
}
