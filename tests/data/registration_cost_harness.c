/* PUBLIC DOMAIN NOTICE: United States Government work; see LICENSE.
   This harness calls AFNI's actual routines; no cost formulas are duplicated. */
#include "mri_genalign.c"

static void printvec(const char *name, float *v, int n){
  printf("%s",name); for(int i=0;i<n;i++) printf(" %.9g",v[i]); puts("");
}
static void identity_warp(int npar, float *params, int n, float *x, float *y, float *z,
                          float *xo, float *yo, float *zo){
  for(int i=0;i<n;i++){xo[i]=x[i]+2; yo[i]=y[i]; zo[i]=z[i];}
}
static void run_case(int which){
  int n = which==8?9:which==9?10:(which==14 || which==15)?960:240;
  float x[960],y[960],w[960];
  for(int i=0;i<n;i++){
    /* Integer/rational inputs are deterministic across libm implementations. */
    x[i]=(float)((i*37+11)%101)/8.0f-3.0f;
    y[i]=(float)((i*19+7)%89)/16.0f + x[i]*x[i]/8.0f;
    w[i]=i%7==0?0.0f:(float)(1+i%5)/4.0f;
    if(which==1) y[i]=2*x[i]+1;
    if(which==2) y[i]=-3*x[i]+2;
    if(which==3) y[i]=(float)((i*47+23)%113)/8.0f;
    if(which==4) x[i]=4;
    if(which==5 && i<60) {x[i]=3;y[i]=2;}
    if(which==14 || which==15) {x[i]+=4;y[i]+=2;}
    if(which==16) y[i]=(i<120?1.0f:-1.0f)*x[i]+(float)(i%3)/8.0f;
    if(which==10) {x[i]=(float)i; y[i]=(float)(n-i);}
  }
  GA_setup setup; memset(&setup,0,sizeof(setup)); gstup=&setup; setup.npt_match=n;
  setup.ajbot=-4;setup.ajclip=12;setup.bsbot=-40;setup.bsclip=40;
  if(which==14 || which==15) {setup.ajbot=0;setup.ajclip=20;setup.bsbot=0;setup.bsclip=40;}
  if(which==4 || which==10) {setup.ajbot=setup.bsbot=1;setup.ajclip=setup.bsclip=-1;}
  clear_2Dhist(); set_2Dhist_xybin(0,NULL,NULL); set_2Dhist_xyclip(0,NULL,NULL);
  set_2Dhist_hbin(which==6?17:0);set_2Dhist_hpower(which==7?0.5:0.33333333333);
  float xb[]={-4,-2,0,3,8,12},yb[]={-40,-4,0,8,20,40};
  if(which==11) set_2Dhist_xybin(5,xb,yb);
  if(which==14) set_2Dhist_xyclip(n,x,y);
  if(which==15) set_2Dhist_xybin_eqhigh(9,n,x,y);
  int sizes[4], *indices[4]; GA_BLOK_set blocks; memset(&blocks,0,sizeof(blocks));
  blocks.num=n<60?1:4; blocks.nelm=sizes;blocks.elm=indices;blocks.ppow=which==12?1.5f:1.0f;
  for(int b=0;b<blocks.num;b++){
    sizes[b]=n<60?n:n/4;indices[b]=malloc(sizeof(int)*sizes[b]);
    for(int i=0;i<sizes[b];i++)indices[b][i]=b*(n/4)+i;
  }
  setup.blokset=&blocks;
  float *wp=(which==0 || which==5 || which==6 || which==11 || which==12 || which==13)?w:NULL;
  printf("case case%d\n",which);printvec("source",x,n);printvec("base",y,n);
  if(wp)printvec("weights",w,n);
  printf("ranges %.9g %.9g %.9g %.9g\n",setup.ajbot,setup.ajclip,setup.bsbot,setup.bsclip);
  printf("hist %d %.12g\n",which==6?17:0,which==7?0.5:0.33333333333);
  if(which==11) {printvec("source_edges",xb,6);printvec("base_edges",yb,6);}
  if(which==14) {float a,b,c,d;get_2Dhist_xyclip(&a,&b,&c,&d);printf("clips %.9g %.9g %.9g %.9g\n",a,b,c,d);puts("prepare clipped");}
  if(which==15) {float *a,*b;int nb=get_2Dhist_xybin(&a,&b);printvec("source_edges",a,nb+1);printvec("base_edges",b,nb+1);puts("prepare equal_population");}
  printf("power %.9g\n",blocks.ppow);
  printf("local_flags %d %d\n",AFNI_yesenv("AFNI_LPC_UNWTBLOK"),AFNI_yesenv("AFNI_LPC_OLDWSUM"));
  for(int b=0;b<blocks.num;b++){printf("block");for(int i=0;i<sizes[b];i++)printf(" %d",indices[b][i]);puts("");}
  if(which==13){
    setup.bsmask=mri_new_vol(10,10,3,MRI_byte);setup.ajmask=mri_new_vol(10,10,3,MRI_byte);
    memset(MRI_BYTE_PTR(setup.bsmask),1,300);memset(MRI_BYTE_PTR(setup.ajmask),1,300);
    setup.nbsmask=setup.najmask=300;setup.ajim=setup.ajmask;setup.bsim=setup.bsmask;setup.wfunc=identity_warp;
    printf("overlap %.9g\n",GA_get_warped_overlap_fraction());
  }
  const int methods[]={1,3,4,5,7,8,9,11,12,13,14};
  const char *names[]={"ls","mi","crM","nmi","hel","crA","crU","lpc","lpa","lpc+","lpa+"};
  GA_setup_micho(0.4,0.2,0.2,0.4,0.4); /* actual bare CLI defaults */
  for(int i=0;i<11;i++){
    clear_2Dhist(); /* prevent stale-histogram behavior for n<=9 */
    double value=GA_scalar_costfun(methods[i],n,x,y,wp);
    printf("cost %s %.17g\n",names[i],value);
  }
  GA_setup_micho(0.5,0.0,0.2,1.0,0.5);
  printf("cost lpa+hel:0.5+crA:1+ov:0.5 %.17g\n",GA_scalar_costfun(14,n,x,y,wp));
  GA_setup_micho(0,0,0,0,0.5);
  printf("cost lpc+hel:0+mi:0+nmi:0+crA:0+ov:0.5 %.17g\n",GA_scalar_costfun(13,n,x,y,wp));
  puts("end");
  for(int b=0;b<blocks.num;b++)free(indices[b]);
  if(setup.bsmask) {mri_free(setup.bsmask);mri_free(setup.ajmask);}
}
static void geometry(void){
  int types[]={GA_BLOK_BALL,GA_BLOK_CUBE,GA_BLOK_RHDD,GA_BLOK_TOHD};
  for(int shape=0;shape<4;shape++) for(int sparse=0;sparse<(shape==3?4:3);sparse++){
    float im[200],jm[200],km[200];int n=0;
    if(sparse==1)for(int i=0;i<11*10*7;i+=4){im[n]=i%11;jm[n]=(i/11)%10;km[n]=i/110;n++;}
    float radius=4.3f;
    if(sparse==3){radius=cbrtf(555.0f*3.0f/4.0f);radius=sqrtf(radius*radius+4.0f);radius=MAX(radius,1.2345f*4.5f);}
    GA_BLOK_set *b=create_GA_BLOK_set(11,10,sparse==2?1:7,1,1.5,2,n,sparse==1?im:NULL,sparse==1?jm:NULL,sparse==1?km:NULL,types[shape],radius,0,1,0);
    printf("geometry %d %d\n",shape,sparse);
    for(int j=0;j<b->num;j++){printf("block");for(int i=0;i<b->nelm[j];i++)printf(" %d",b->elm[j][i]);puts("");free(b->elm[j]);}
    puts("end");free(b->elm);free(b->nelm);free(b);
  }
}
int main(int argc,char **argv){if(argc>1){run_case(5);return 0;}for(int i=0;i<17;i++)run_case(i);geometry();return 0;}
