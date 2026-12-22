// Shared orthographic renderer. Each pixel retains its frontmost triangle's
// largest barycentric weight for picking a node on the visible surface.
function corticalRenderer(canvas,xyz,f,overlay,compact=false){
const n=xyz.length/3;
const normals=new Float32Array(n*3), pts=new Float32Array(n*3);
const light=new Float32Array(n), near=compact?null:Array.from({length:n},()=>new Set());
for(let i=0;i<f.length;i+=3){
  const a=f[i]*3,b=f[i+1]*3,c=f[i+2]*3;
  const u=xyz[b]-xyz[a],w=xyz[b+1]-xyz[a+1],z=xyz[b+2]-xyz[a+2];
  const x=xyz[c]-xyz[a],y=xyz[c+1]-xyz[a+1],t=xyz[c+2]-xyz[a+2];
  for(const j of [a,b,c]){
    normals[j]+=w*t-z*y; normals[j+1]+=z*x-u*t; normals[j+2]+=u*y-w*x;
  }
  if(near){near[a/3].add(b/3).add(c/3);near[b/3].add(a/3).add(c/3);near[c/3].add(a/3).add(b/3);}
}
let sign=0;
for(let i=0;i<xyz.length;i++)sign+=xyz[i]*normals[i];
const sulcus=new Float32Array(n);
for(let i=0;i<n;i++){
  const j=3*i,mag=Math.hypot(normals[j],normals[j+1],normals[j+2])||1;
  for(let k=0;k<3;k++)normals[j+k]*=Math.sign(sign)/mag;
  if(!near)continue;
  let curvature=0;
  for(const m of near[i])for(let k=0;k<3;k++)curvature+=normals[j+k]*(xyz[j+k]-xyz[3*m+k]);
  sulcus[i]=Math.min(1,Math.max(-1,curvature/near[i].size));
}
function render({yaw,pitch,mode,drag,colors,seed,focus=seed,zoom=1,hits,landmark,triangle,edges=false}){
  const ctx=canvas.getContext('2d');
  if(!canvas.clientWidth)return;
  const dpr=drag?1:Math.min(2,Math.max(1.5,devicePixelRatio));
  const width=canvas.width=Math.round(canvas.clientWidth*dpr),height=canvas.height=Math.round(canvas.clientHeight*dpr);
  const image=ctx.createImageData(width,height),pixels=image.data;
  const depth=new Float32Array(width*height).fill(-Infinity);
  const nodeIDs=new Int32Array(width*height).fill(-1);
  const cy=Math.cos(yaw),sy=Math.sin(yaw),cp=Math.cos(pitch),sp=Math.sin(pitch);
  let x0=Infinity,x1=-Infinity,y0=Infinity,y1=-Infinity;
  for(let i=0;i<n;i++){
    const j=i*3,z=xyz[j+2]*cy-xyz[j]*sy;
    const x=pts[j]=xyz[j]*cy+xyz[j+2]*sy,y=pts[j+1]=xyz[j+1]*cp-z*sp;
    pts[j+2]=xyz[j+1]*sp+z*cp;
    x0=Math.min(x0,x);x1=Math.max(x1,x);y0=Math.min(y0,y);y1=Math.max(y1,y);
    const nz=normals[j+2]*cy-normals[j]*sy;
    const diffuse=-(normals[j]*cy+normals[j+2]*sy)*.36+(normals[j+1]*cp-nz*sp)*.56+(normals[j+1]*sp+nz*cp)*.72;
    light[i]=Math.min(1,Math.max(.09,.44+.40*diffuse+.16*sulcus[i]+pts[j+2]*.003));
  }
  const scale=zoom*Math.min(width*.94/(x1-x0),height*.90/(y1-y0));
  // With a source triangle, center the zoom at the interpolated point.
  const anchor=k=>triangle
    ?triangle.ids.reduce((v,id,i)=>v+pts[3*id+k]*triangle.weights[i],0)
    :pts[3*focus+k];
  const centerX=zoom>1?anchor(0):(x0+x1)*.5;
  const centerY=zoom>1?anchor(1):(y0+y1)*.5;
  for(let j=0;j<pts.length;j+=3){
    pts[j]=(pts[j]-centerX)*scale+width/2;
    pts[j+1]=height*.50-(pts[j+1]-centerY)*scale;
  }
  for(let i=0;i<f.length;i+=3){
    const a=f[i],b=f[i+1],c=f[i+2],ax=pts[a*3],ay=pts[a*3+1],bx=pts[b*3],by=pts[b*3+1],cx=pts[c*3],cy=pts[c*3+1];
    const det=(by-cy)*(ax-cx)+(cx-bx)*(ay-cy);
    if(Math.abs(det)<.001)continue;
    const left=Math.max(0,Math.floor(Math.min(ax,bx,cx))),right=Math.min(width-1,Math.ceil(Math.max(ax,bx,cx)));
    const top=Math.max(0,Math.floor(Math.min(ay,by,cy))),bottom=Math.min(height-1,Math.ceil(Math.max(ay,by,cy)));
    for(let y=top;y<=bottom;y++)for(let x=left;x<=right;x++){
      const l=((by-cy)*(x-cx)+(cx-bx)*(y-cy))/det;
      if(l<0)continue;
      const m=((cy-ay)*(x-cx)+(ax-cx)*(y-cy))/det,r=1-l-m;
      if(m<0||r<0)continue;
      const p=y*width+x,z=l*pts[a*3+2]+m*pts[b*3+2]+r*pts[c*3+2];
      if(depth[p]>=z)continue;
      depth[p]=z;nodeIDs[p]=l>m&&l>r?a:m>r?b:c;
      const s=light[a]*l+light[b]*m+light[c]*r;
      const t=overlay?(overlay[a]*l+overlay[b]*m+overlay[c]*r):0;
      const j=p*4;
      const wire=mode===2&&Math.min(l,m,r)*Math.sqrt(Math.abs(det))<.44*dpr;
      if(mode===3){
        // Tint the 20 parent faces and soften subpixel lines at high LD.
        const face=Math.floor(20*i/f.length);
        const edge=Math.min(l,m,r)*Math.sqrt(Math.abs(det))/dpr;
        const stroke=Math.min(1,Math.sqrt(Math.abs(det))/(5*dpr))*Math.max(0,1-edge/.76);
        const shade=(.54+.53*s)*(1-.72*stroke);
        pixels[j]=(113+face%4*26)*shade;
        pixels[j+1]=(191+face%4*12)*shade;
        pixels[j+2]=(193+face%4*10)*shade;
      }else if(landmark?.[nodeIDs[p]]){
        const shade=.69+.42*s;
        pixels[j]=255*shade;pixels[j+1]=221*shade;pixels[j+2]=24*shade;
      }else if(hits?.[nodeIDs[p]]){
        const shade=wire?.45:.48+.62*s;
        pixels[j]=18*shade; pixels[j+1]=224*shade; pixels[j+2]=235*shade;
      }else if(colors&&mode===4){
        // Shade a single parcel color per pixel without mixing adjacent labels.
        const offset=3*nodeIDs[p];
        for(let k=0;k<3;k++)pixels[j+k]=colors[offset+k]*(.38+.76*s);
      }else if(colors&&mode===0){
        for(let k=0;k<3;k++){
          const color=colors[3*a+k]*l+colors[3*b+k]*m+colors[3*c+k]*r;
          pixels[j+k]=color*(.32+.82*s);
        }
      }else if(mode===0&&t>=4){
        const heat=Math.min(1,Math.sqrt((t-4)/5)),shade=.53+.56*s;
        pixels[j]=(219+60*heat)*shade;pixels[j+1]=(60+122*heat)*shade;pixels[j+2]=(15+22*heat)*shade;
      }else{
        const g=wire?35:20+205*s;
        pixels[j]=g-5;pixels[j+1]=g;pixels[j+2]=g+1;
      }
      if(edges){
        const size=Math.sqrt(Math.abs(det))/dpr;
        const line=Math.min(1,size/5)*Math.max(0,1-Math.min(l,m,r)*size/.8);
        for(let k=0;k<3;k++)pixels[j+k]*=1-.63*line;
      }
      pixels[j+3]=255;
    }
  }
  // Darken folds behind nearby ridges.
  if(!drag)for(let p=0;p<depth.length;p++){
    if(nodeIDs[p]<0)continue;
    let shadow=0;
    for(const step of [5,14]){
      const d=Math.round(step*dpr);
      for(const q of [d,-d,d*width,-d*width])if(depth[p+q]>depth[p]+step*.5)shadow+=.077;
    }
    const k=p*4;
    for(let ch=0;ch<3;ch++)pixels[k+ch]*=1-shadow;
  }
  ctx.putImageData(image,0,0);
  canvas.pickIDs=nodeIDs;
  if(triangle){
    const x=anchor(0),y=anchor(1),z=anchor(2);
    const hidden=depth[Math.floor(y)*width+Math.floor(x)]>z+1.2;
    ctx.save();
    ctx.beginPath();
    triangle.ids.forEach(id=>ctx.lineTo(pts[id*3],pts[id*3+1]));
    ctx.closePath();
    if(hidden)ctx.setLineDash([3*dpr,2*dpr]);
    ctx.lineWidth=3.5*dpr;ctx.strokeStyle='#142736';ctx.stroke();
    ctx.lineWidth=1.8*dpr;ctx.strokeStyle='white';ctx.stroke();
    if(!hidden)triangle.ids.forEach((id,i)=>{
      ctx.beginPath();
      ctx.arc(pts[id*3],pts[id*3+1],(zoom>1?6:3.4)*dpr,0,2*Math.PI);
      ctx.fillStyle=triangle.colors[i];ctx.fill();ctx.stroke();
    });
    ctx.restore();
    return hidden;
  }
  if(seed===undefined)return;
  const mark=(id,selected)=>{
    const x=pts[3*id],y=pts[3*id+1],z=pts[3*id+2];
    if(x<0||y<0||x>=width||y>=height)return;
    const hidden=depth[Math.floor(y)*width+Math.floor(x)]>z+1.2;
    if(hidden&&!selected)return;
    ctx.beginPath();ctx.arc(x,y,(selected?6:2.6)*dpr,0,Math.PI*2);
    ctx.lineWidth=(selected?2.2:1)*dpr;
    ctx.strokeStyle='#fff';ctx.shadowBlur=3*dpr;ctx.shadowColor='#112425';
    if(hidden)ctx.setLineDash([3*dpr,2*dpr]);
    else {ctx.fillStyle=selected?'#e34c1a':'#0a4650';ctx.fill()}
    ctx.stroke();ctx.shadowBlur=0;ctx.setLineDash([]);
    return hidden;
  };
  if(hits&&zoom>=3)hits.forEach((found,id)=>{if(found&&id!==seed)mark(id,false)});
  return mark(seed,true);
}
return {render,near};
}

(() => {
const canvas=document.querySelector('#brain');
const probe=document.querySelector('#probe'), modeButtons=document.querySelectorAll('#views button');
const {vertices:v,faces:f}=cortex, n=v.length/4;
const xyz=new Float32Array(n*3),overlay=new Float32Array(n);

let yaw=0,pitch=0,mode=0,drag=null,scheduled=false;
for(let i=0;i<n;i++){
  overlay[i]=v[4*i+3]/1000;
  xyz[3*i]=-v[4*i+1]/100-18.8;
  xyz[3*i+1]=v[4*i+2]/100-16.4;
  xyz[3*i+2]=-v[4*i]/100-32;
}
const viewer=corticalRenderer(canvas,xyz,f,overlay);
function render(){
  scheduled=false;
  viewer.render({yaw,pitch,mode,drag});
}
function draw(){probe.hidden=true;if(!scheduled){scheduled=true;requestAnimationFrame(render)}}
function reset(){yaw=0;pitch=0;draw()}
canvas.onpointerdown=e=>{canvas.setPointerCapture(e.pointerId);drag={x:e.clientX,y:e.clientY,yaw,pitch,moved:false}};
canvas.onpointermove=e=>{
  if(!drag)return;
  const dx=e.clientX-drag.x,dy=e.clientY-drag.y;
  if(Math.hypot(dx,dy)<3&&!drag.moved)return;
  drag.moved=true;yaw=drag.yaw+dx*.009;pitch=drag.pitch+dy*.009;draw();
};
canvas.onpointerup=e=>{
  const click=drag&&!drag.moved;drag=null;
  if(!click){draw();return}
  const rect=canvas.getBoundingClientRect(),x=e.clientX-rect.left,y=e.clientY-rect.top;
  const node=canvas.pickIDs[Math.floor(y*canvas.height/rect.height)*canvas.width+Math.floor(x*canvas.width/rect.width)];
  probe.hidden=!(node>=0);
  if(node>=0){
    probe.style.left=Math.max(84,Math.min(rect.width-84,x))+'px';
    probe.style.top=Math.max(43,y)+'px';probe.textContent='Node '+node+' · t '+(v[4*node+3]/1000).toFixed(3);
  }
};
canvas.onpointercancel=()=>{drag=null;draw()};
canvas.onkeydown=e=>{
  if(!e.key.startsWith('Arrow'))return;
  e.preventDefault();yaw+=e.key==='ArrowLeft'?-.14:e.key==='ArrowRight'?.14:0;
  pitch+=e.key==='ArrowUp'?-.14:e.key==='ArrowDown'?.14:0;draw();
};
modeButtons.forEach((btn,i)=>btn.onclick=()=>{
  mode=i;modeButtons.forEach((b,j)=>b.setAttribute('aria-pressed',i===j));
  document.querySelector('#legend').hidden=i!==0;draw();
});
document.querySelector('#reset').onclick=reset;
new ResizeObserver(draw).observe(canvas);draw();
})();
