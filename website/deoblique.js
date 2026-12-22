'use strict';

// The offline bundle contains two actual 3dWarp outputs. 3drefit shares
// the input bytes after an exhaustive check in tools/deoblique.py.
async function initDeoblique(data,volume){
  try{
    await new Promise((resolve,reject)=>{
      const script=document.createElement('script');
      script.src='deoblique-data.js?v=teaching3';
      script.onload=resolve;
      script.onerror=reject;
      document.head.append(script);
    });
    const bundle=window.deobliqueData, count=bundle.shape.reduce((a,b)=>a*b);
    const [linear,nn]=await Promise.all([bundle.linear,bundle.nn].map(b=>decodeTeachingBrick(b,count)));
    code('deobC',bundle.code[0]);
    code('deobRust',bundle.code[1]);
    $('deobFacts').textContent='3drefit kept all '+volume.length.toLocaleString('en-US')+
      ' input values at the same indices. Here 3dWarp reverses i and j and expands the field of view to enclose the tilted grid. Its two interpolation methods differ at '+
      bundle.changed.toLocaleString('en-US')+' of '+count.toLocaleString('en-US')+' output voxels.';
    bindDeoblique(data,volume,bundle,linear,nn);
    $('deobReady').hidden=false;
    $('deobStatus').hidden=true;
  }catch(err){
    console.error(err);
    $('deobStatus').textContent='Could not load the AFNI results. Check deoblique-data.js and gzip support.';
  }
}

function bindDeoblique(data,volume,bundle,linear,nn){
  const panels=all('#deobLab figure'), inputs=all('#deobLab input');
  const modes=[$('deobIndex'),$('deobWorld')], methods=[$('deobLinear'),$('deobNN')];
  const start=[102,56,143], width=300, n=data.size;
  let ijk=start.slice(), world=true, nearest=false;
  const ras=m=>m.map((row,i)=>row.map(v=>i<2?-v:v));
  const matrices=[ras(data.real),ras(data.card),bundle.ras];
  const original=[n,n,n], shapes=[original,original,bundle.shape];
  const point=(m,q)=>m.map(r=>r[3]+q[0]*r[0]+q[1]*r[1]+q[2]*r[2]);
  // All three grids have an independent left-right axis and a sagittal 2x2 block.
  function inverse(m,p){
    const [x,y,z]=p.map((v,a)=>v-m[a][3]);
    const det=m[1][1]*m[2][2]-m[1][2]*m[2][1];
    return [x/m[0][0],(y*m[2][2]-z*m[1][2])/det,(z*m[1][1]-y*m[2][1])/det];
  }
  const fmt=p=>p.map(v=>(Math.abs(v)<.005?0:v).toFixed(2)).join(', ');
  const offset=([i,j,k],[nx,ny])=>i+nx*(j+ny*k);
  const gap=(p,q)=>Math.hypot(...p.map((v,a)=>v-q[a])).toFixed(2);
  const clamp=v=>Math.min(n-1,Math.max(0,Math.round(v)));
  function draw(index,bytes,q,pos,target){
    const panel=panels[index], canvas=panel.querySelector('canvas');
    const g=canvas.getContext('2d'), w=canvas.width, m=matrices[index];
    const [nx,ny,nz]=shapes[index], tint=getComputedStyle(panel).getPropertyValue('--color').trim();
    // Cache a native j,k slice. The affine places its pixel centers in world space.
    if(panel.bytes!==bytes||panel.i!==q[0]){
      const slice=document.createElement('canvas');
      slice.width=ny;slice.height=nz;
      const ctx=slice.getContext('2d'), img=ctx.createImageData(ny,nz);
      for(let a=0;a<ny*nz;a++){
        const v=bytes[q[0]+nx*a];
        img.data.fill(1.95*v,4*a,4*a+3);
        img.data[4*a+3]=v?255:0;
      }
      ctx.putImageData(img,0,0);
      panel.bytes=bytes;panel.i=q[0];panel.slice=slice;
    }
    g.save();g.fillStyle='#10191c';g.fillRect(0,0,w,w);
    g.translate(w/2,w/2);g.scale(w/width,w/width);
    g.save();
    g.transform(-m[1][1],-m[2][1],-m[1][2],-m[2][2],-m[1][3],-m[2][3]);
    g.drawImage(panel.slice,-.5,-.5);
    g.strokeStyle=tint+'aa';g.lineWidth=1;g.strokeRect(-.5,-.5,ny,nz);
    g.restore();
    g.fillStyle='#eaf2f2';g.font='bold 13px monospace';g.textAlign='center';g.textBaseline='middle';
    for(const [label,x,y] of [['A',-137,0],['P',137,0],['S',0,-137],['I',0,137]])g.fillText(label,x,y);
    if(index){
      g.beginPath();g.arc(-target[1],-target[2],9,0,Math.PI*2);
      g.setLineDash([3,2]);g.strokeStyle='#fff';g.lineWidth=1.3;g.stroke();g.setLineDash([]);
    }
    if(pos){
      g.translate(-pos[1],-pos[2]);
      g.beginPath();g.arc(0,0,3,0,Math.PI*2);
      for(let a=0;a<4;a++){g.moveTo(5,0);g.lineTo(17,0);g.rotate(Math.PI/2)}
      g.lineWidth=4;g.strokeStyle='#000b';g.stroke();g.lineWidth=2;g.strokeStyle=tint;g.stroke();
    }
    g.restore();
  }

  function update(){
    pressed(modes,+world);pressed(methods,+nearest);
    inputs.forEach((input,a)=>{if(input.valueAsNumber!==ijk[a])input.value=ijk[a]});
    const target=point(matrices[0],ijk);
    const results=panels.map((panel,index)=>{
      const m=matrices[index], shape=shapes[index], bytes=index===2?(nearest?nn:linear):volume;
      const fractional=index?inverse(m,target):ijk;
      const q=world?fractional.map(Math.round):ijk;
      const inside=q.every((v,a)=>v>=0&&v<shape[a]);
      const pos=inside?point(m,q):null, at=inside?offset(q,shape):null;
      draw(index,bytes,q,pos,target);
      panel.querySelector('output').textContent=inside?'Value '+bytes[at]:'Outside grid';
      panel.querySelector('div').textContent='IJK  '+q.join(', ')+'\nRAS  '+(inside?fmt(pos):'—');
      panel.querySelector('small:last-child').textContent=!index?'Selected input center':
        inside?gap(pos,target)+' mm from input point':'No stored voxel';
      return {fractional,pos,at};
    });
    const [,refit,warp]=results;
    const shift=gap(point(matrices[1],ijk),target);
    $('deobRefitTitle').textContent='3drefit · '+shift+' mm at the same IJK';
    $('deobRefitNote').textContent='The original value '+volume[results[0].at]+' stays at IJK ['+ijk.join(', ')+']. '+
      (world?'The input point falls at refit IJK ['+fmt(refit.fractional)+']'+(refit.pos?'. The display reads its nearest voxel.':', outside the grid.'):
       'The new header assigns that voxel the cardinal coordinates shown above.');
    $('deobWarpTitle').textContent='3dWarp · '+(nearest?'nearest neighbor':'linear');
    $('deobWarpNote').textContent='The input point falls at warp IJK ['+fmt(warp.fractional)+']. '+
      (warp.pos?'The displayed output center maps back to input IJK ['+fmt(inverse(matrices[0],warp.pos))+']. Stored values here are '+linear[warp.at]+' with linear interpolation and '+nn[warp.at]+' with nearest neighbor.':'It lies outside the output grid.');
    const args='"$src" "$work/refit+orig.HEAD" "$work/'+(nearest?'nn':'warp')+'+orig.HEAD" '+(world?'ras':'ijk')+' '+ijk.join(' ');
    $('deobRun').textContent=[
      'src=fixtures/tilt+orig.HEAD',
      'work=$(mktemp -d)',
      '3dcopy "$src" "$work/refit"',
      '3drefit -deoblique "$work/refit+orig"',
      '3dWarp -deoblique -linear -prefix "$work/warp" "$src"',
      '3dWarp -deoblique -NN -prefix "$work/nn" "$src"','',
      './deoblique-c '+args,
      'cargo run --example deoblique -- '+args
    ].join('\n');
  }

  modes.forEach((b,i)=>b.onclick=()=>{world=!!i;update()});
  methods.forEach((b,i)=>b.onclick=()=>{nearest=!!i;update()});
  $('deobStart').onclick=()=>{ijk=start.slice();update()};
  $('deobCenter').onclick=()=>{ijk=[96,96,96];update()};
  inputs.forEach((input,a)=>{
    input.oninput=()=>{if(input.validity.valid){ijk[a]=input.valueAsNumber;update()}};
    input.onchange=()=>{input.value=ijk[a]};
  });
  const canvas=panels[0].querySelector('canvas');
  function pick(e){
    const r=canvas.getBoundingClientRect();
    const y=(.5-(e.clientX-r.left)/r.width)*width, z=(.5-(e.clientY-r.top)/r.height)*width;
    const [,j,k]=inverse(matrices[0],[0,y,z]);
    ijk[1]=clamp(j);ijk[2]=clamp(k);update();
  }
  canvas.onpointerdown=e=>{canvas.setPointerCapture(e.pointerId);pick(e)};
  canvas.onpointermove=e=>{if(canvas.hasPointerCapture(e.pointerId))pick(e)};
  canvas.onkeydown=e=>{
    const step={ArrowLeft:[1,1],ArrowRight:[1,-1],ArrowUp:[2,1],ArrowDown:[2,-1]}[e.key];
    if(!step)return;
    e.preventDefault();ijk[step[0]]=clamp(ijk[step[0]]+step[1]);update();
  };
  update();
}
