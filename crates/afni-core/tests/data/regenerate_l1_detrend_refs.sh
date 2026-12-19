#!/usr/bin/env bash
# Regenerate tests/data/conformance/l1_detrend.ref with AFNI's `cl1_solve`
# source and the thin basis/detrending wrapper from THD_generic_detrend_L1.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
afni="${AFNI_SRC:-$HOME/Documents/Programming/afni}"
out="${REGEN_OUT:-$here/conformance/l1_detrend.ref}"
[ -f "$afni/src/cl1.c" ] || {
  echo "AFNI source not found; set AFNI_SRC" >&2
  exit 1
}
command -v cc >/dev/null || { echo "need cc" >&2; exit 1; }
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cat > "$work/harness.c" <<'C'
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
float cl1_solve(int,int,float*,float**,float*,int);
static double plegendre(double x,int m){
  if(m==0) return 1.0; if(m==1) return x;
  double p0=1.0,p1=x;
  for(int k=2;k<=m;k++){ double next=((2.0*k-1.0)*x*p1-(k-1.0)*p0)/k; p0=p1; p1=next; }
  return p1;
}
int main(void){
  char tag[32], name[128]; int n,polort,nort;
  while(scanf("%31s",tag)==1){
    if(strcmp(tag,"case")!=0) return 1;
    if(scanf("%127s",name)!=1) return 1;
    if(scanf("%*s %d %d %d",&n,&polort,&nort)!=3) return 1;
    float *data=malloc(sizeof(float)*n);
    float **orts=nort?malloc(sizeof(float*)*nort):NULL;
    scanf("%*s");
    for(int i=0;i<n;i++){ double value; scanf("%lf",&value); data[i]=(float)value; }
    for(int j=0;j<nort;j++){
      orts[j]=malloc(sizeof(float)*n); scanf("%*s");
      for(int i=0;i<n;i++){ double value; scanf("%lf",&value); orts[j][i]=(float)value; }
    }
    printf("case %s\nparams %d %d %d\nin",name,n,polort,nort);
    for(int i=0;i<n;i++) printf(" %.9g",data[i]);
    printf("\n");
    for(int j=0;j<nort;j++){
      printf("ort"); for(int i=0;i<n;i++) printf(" %.9g",orts[j][i]); printf("\n");
    }
    int nref=polort+1+nort; float *fit=malloc(sizeof(float)*nref);
    float **refs=malloc(sizeof(float*)*nref), xmid=0.5f*(n-1), xfac=1.0f/xmid;
    for(int j=0;j<=polort;j++){
      refs[j]=malloc(sizeof(float)*n);
      for(int i=0;i<n;i++) refs[j][i]=(float)plegendre(xfac*(i-xmid),j);
    }
    for(int j=0;j<nort;j++) refs[polort+1+j]=orts[j];
    if(cl1_solve(n,nref,data,refs,fit,0)<0.0f) return 2;
    for(int i=0;i<n;i++) for(int j=0;j<nref;j++) data[i]-=fit[j]*refs[j][i];
    printf("fit");
    for(int j=0;j<nref;j++) printf(" %.9g",fit[j]);
    printf("\nout");
    for(int i=0;i<n;i++) printf(" %.9g",data[i]);
    printf("\nend\n\n");
    for(int j=0;j<=polort;j++) free(refs[j]);
    free(refs); for(int j=0;j<nort;j++) free(orts[j]);
    free(orts); free(fit); free(data);
  }
  return 0;
}
C

cc -O1 -I"$afni/src" -I"$afni/src/f2c" "$work/harness.c" "$afni/src/cl1.c" -lm -o "$work/harness" 2>"$work/cc.log" || {
  cat "$work/cc.log" >&2
  exit 1
}

python3 - > "$work/cases.txt" <<'PY'
import math

def emit(name, n, polort, orts, values):
    print("case", name)
    print("params", n, polort, len(orts))
    print("in", *values)
    for ort in orts:
        print("ort", *ort)

emit("constant_outliers", 11, 0, [], [3,3,3,30,3,3,-20,3,3,3,3])
n=17; x=[2*i/(n-1)-1 for i in range(n)]
y=[1.25-2.5*t+0.15*math.sin(5*i) for i,t in enumerate(x)]
y[2]+=20; y[13]-=15
emit("linear_outliers",n,1,[],y)
n=21; x=[2*i/(n-1)-1 for i in range(n)]
y=[2-0.7*t+1.3*(0.5*(3*t*t-1))+0.08*math.cos(3*i) for i,t in enumerate(x)]
y[5]+=12; y[18]-=9
emit("quadratic_outliers",n,2,[],y)
n=19; ort=[math.sin(0.43*i) for i in range(n)]
y=[4.2*ort[i]+0.1*math.cos(0.7*i) for i in range(n)]; y[7]+=8
emit("ort_only",n,-1,[ort],y)
n=23; x=[2*i/(n-1)-1 for i in range(n)]; ort=[math.cos(0.31*i) for i in range(n)]
y=[0.8+1.7*x[i]-2.2*ort[i]+0.06*math.sin(0.9*i) for i in range(n)]; y[3]+=11; y[20]-=7
emit("polynomial_and_ort",n,1,[ort],y)
n=31; x=[2*i/(n-1)-1 for i in range(n)]
ort1=[math.sin(0.27*i) for i in range(n)]; ort2=[math.cos(0.53*i) for i in range(n)]
y=[1.1-0.4*x[i]+0.9*(0.5*(3*x[i]*x[i]-1))-0.3*(0.5*(5*x[i]**3-3*x[i]))+1.7*ort1[i]-0.8*ort2[i]+0.03*math.sin(1.7*i) for i in range(n)]
y[4]+=13; y[16]-=10; y[27]+=6
emit("cubic_and_two_orts",n,3,[ort1,ort2],y)
n=37; x=[2*i/(n-1)-1 for i in range(n)]
def legendre(t, order):
    if order == 0: return 1.0
    if order == 1: return t
    p0,p1=1.0,t
    for k in range(2,order+1): p0,p1=p1,((2*k-1)*t*p1-(k-1)*p0)/k
    return p1
y=[sum(((-1)**j)*(0.2+0.15*j)*legendre(t,j) for j in range(6))+0.02*math.cos(1.3*i) for i,t in enumerate(x)]
y[8]-=14; y[29]+=17
emit("fifth_order",n,5,[],y)
PY

{
  "$work/harness" < "$work/cases.txt"
  printf '# afni_version '
  afni -ver 2>/dev/null || true
} > "$out"
