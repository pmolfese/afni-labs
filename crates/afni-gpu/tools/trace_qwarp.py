"""Prepare a private 3dQwarp probe from an AFNI source tree.

Compile the generated 3dQwarp.c with the original source directory on
the include path. Run the binary in a new private working directory.
Default captures level 1 patches 1-2. --strain captures level 3 patches
1-2 and 27-28. Both stop without writing an output dataset.
--resume loads the first three arrays of in.bin at entry to level 3 and
logs accepted.txt through the end of the fit. --rescore uses the same
checkpoint and evaluates rows.txt at the first box only.
The binary dumps contain both images and the incoming displacement fields.
"""
import argparse
from pathlib import Path


def instrument(source, strain=False):
    function = source.index("double IW3D_scalar_costfun( int npar , double *dpar )\n{")
    result = source.index("   return cost ;", function)
    start = source.index("   parvec = (double *)malloc(sizeof(double)*Hnparmap)", result)
    level = 3 if strain else 1
    stop = 29 if strain else 3
    cost = 'fprintf(trace_out,"%.17g",cost);'
    extra = args = stress = ""
    if strain:
        cost = 'fprintf(trace_out,"%.17g %.17g",cost,(double)Hpenn);'
        extra, args = " %.17g %.17g", ",Hpen_fff,Hpen_sum"
        # Evaluate two bounded probes after NEWUOA returns. The regular
        # final evaluation reloads all patch outputs before the commit.
        stress = r"""
   if(trace_out){
     double compress[12]={0}, twist[12]={0};
     compress[3]=compress[6]=compress[9]=-0.0421;
     twist[2]=-0.0421; twist[7]=0.0421;
     twist[3]=-0.0421; twist[5]=0.0421;
     IW3D_scalar_costfun(12,compress);
     IW3D_scalar_costfun(12,twist);
   }
"""
    log = r"""
   if(trace_out){
     @COST@
     for(int j=0;j<npar;j++) fprintf(trace_out," %.17g",dpar[j]);
     fprintf(trace_out,"\n");
     if(fflush(trace_out)) exit(1);
   }
""".replace("@COST@", cost)
    setup = r"""
   if(Hlev_now==@LEVEL@){
     if(trace_out && fclose(trace_out)) exit(1);
     trace_out=NULL;
     if(++trace_patch==@STOP@) exit(0);
   }
   if(Hlev_now==@LEVEL@ && (trace_patch<=2 || trace_patch>=27)){
     if(@LEVEL@==3 && !Hpen_use) exit(1);
     if(Hnparmap!=12) exit(1);
     char fn[64];
     sprintf(fn,"patch%d.txt",trace_patch);
     trace_out=fopen(fn,"wx");
     if(!trace_out) exit(1);
     fprintf(trace_out,"%d %d %d %d %d %d %d %d %d@EXTRA@\n",
             Hnx,Hny,Hnz,ibot,jbot,kbot,itop,jtop,ktop@ARGS@);
     sprintf(fn,"patch%d.bin",trace_patch);
     FILE *dump=fopen(fn,"wbx");
     if(!dump) exit(1);
     float *arrays[]={Haawarp->xd,Haawarp->yd,Haawarp->zd,
                      MRI_FLOAT_PTR(BASIM),MRI_FLOAT_PTR(SRCIM),
                      MRI_FLOAT_PTR(Hwtim),MRI_FLOAT_PTR(Haasrcim)};
     size_t n=(size_t)Hnx*Hny*Hnz;
     for(int jj=0;jj<7;++jj)
       if(fwrite(arrays[jj],sizeof(float),n,dump)!=n) exit(1);
     if(fclose(dump)) exit(1);
   }
"""
    setup = (setup.replace("@LEVEL@", str(level)).replace("@STOP@", str(stop))
             .replace("@EXTRA@", extra).replace("@ARGS@", args))
    final = source.index("   need_AH = 1 ;", start)
    return (source[:function] + "static FILE *trace_out; static int trace_patch;\n"
            + source[function:result] + log + source[result:start] + setup
            + source[start:final] + stress + source[final:])


def restart(source, rescore):
    # Keep the original starting-level counter for the penalty multiplier.
    energy = source.index("     (void)IW3D_load_energy(Haawarp) ;  /* initialize energy field for penalty use */")
    source = source[:energy] + r"""
     if(lev==3){
       FILE *f=fopen("in.bin","rb");
       float *v[]={Haawarp->xd,Haawarp->yd,Haawarp->zd};
       if(!f)exit(2);
       for(int k=0;k<3;k++)if(fread(v[k],sizeof(float),Hnxyz,f)!=Hnxyz)exit(2);
       fclose(f);
     }
""" + source[energy:]
    if rescore:
        source = source.replace("if( Hlev_start == 0 || HGRID(0) == 0 )", "if(0)", 1)
        source = source.replace("for( lev=levs ;", "for( lev=3 ;", 1)
        start = source.index("   parvec = (double *)malloc(sizeof(double)*Hnparmap)")
        return source[:start] + r"""
   if(Hlev_now==3){
     if(Hnparmap!=12 || !Hpen_use)exit(2);
     FILE *in=fopen("rows.txt","r"), *out=fopen("costs.txt","wx");
     if(!in || !out)exit(2);
     double row[12]; int n=0;
     while(fscanf(in,"%lf",row)==1){
       for(int i=1;i<12;i++) if(fscanf(in,"%lf",row+i)!=1)exit(2);
       double cost=IW3D_scalar_costfun(12,row);
       fprintf(out,"%.17g %.17g\n",cost,(double)Hpenn);
       n++;
       if(n==1 || n==4 || n==14){
         char name[32]; sprintf(name,"trial%d.bin",n);
         FILE *file=fopen(name,"wbx");
         float *arr[]={Hwval,AHwarp->xd,AHwarp->yd,AHwarp->zd};
         if(!file)exit(2);
         for(int i=0;i<4;i++)if(fwrite(arr[i],sizeof(float),Hnval,file)!=Hnval)exit(2);
         if(fclose(file))exit(2);
       }
     }
     if(!feof(in) || !n || fclose(out))exit(2);
     exit(0);
   }
""" + source[start:]
    final = source.index("   Hcost = IW3D_scalar_costfun( Hnparmap , parvec ) ; /* evaluate at final params */")
    return source[:final] + r"""
   if(Hlev_now>=3){
     static FILE *log;
     if(!log) log=fopen("accepted.txt","wx");
     if(!log)exit(2);
     fprintf(log,"%d %d %d %d %d %d %d",Hlev_now,ibot,jbot,kbot,itop,jtop,ktop);
     for(int j=0;j<Hnparmap;j++) fprintf(log," %.17g",parvec[j]);
     fprintf(log,"\n"); fflush(log);
   }
""" + source[final:]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("afni_src", type=Path)
    parser.add_argument("output", type=Path, help="new directory outside the checkout")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--strain", action="store_true")
    mode.add_argument("--resume", action="store_true")
    mode.add_argument("--rescore", action="store_true")
    args = parser.parse_args()
    driver = (args.afni_src / "3dQwarp.c").read_text()
    if '#include "mri_nwarp.c"' not in driver:
        parser.error("unexpected 3dQwarp.c include layout")
    source = (args.afni_src / "mri_nwarp.c").read_text()
    if args.resume or args.rescore:
        probe = restart(source, args.rescore)
    else:
        probe = instrument(source, args.strain)
    args.output.mkdir(mode=0o700)
    (args.output / "3dQwarp.c").write_text(driver)
    (args.output / "mri_nwarp.c").write_text(probe)


if __name__ == "__main__":
    main()
