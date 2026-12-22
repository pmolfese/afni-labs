'use strict';
const renderIcosahedron=(()=>{
  const grid=$('icoGrid'),wm=$('icoWm'),depth=$('icoDepth'),target=$('icoTarget');
  const inflated=$('icoInflated');
  const paired=()=>location.hash==='#lesson-13-pair';
  const cameraIndex=i=>i===2?1:i;
  const isParcel=()=>$('icoDisplay').value==='4';
  const parcelFile='lh.aparc.a2009s.annot.niml.dset';
  const cameras=[{yaw:Math.PI,pitch:0},{yaw:0,pitch:0}];
  let loading=false,loadingPair=false,model,views=[],direction,queued=false,drag,zoom=1;
  function decode(data,Type){
    const raw=atob(data),bytes=new Uint8Array(raw.length);
    for(let i=0;i<raw.length;i++)bytes[i]=raw.charCodeAt(i);
    return new Type(bytes.buffer);
  }
  function triple(data,i){return Array.from(data.subarray(3*i,3*i+3))}
  function unit(p){const norm=Math.hypot(...p);return p.map(x=>x/norm)}
  function updateModel(ld){
    const m={ld};
    for(const [key,packed] of Object.entries(icoMaps[ld])){
      const types={faces:Uint16Array,nodes:Uint32Array,keys:Int32Array,winner:Uint8Array};
      m[key]=decode(packed,types[key]||Float32Array);
    }
    m.n=m.points.length/3;
    m.thickness=new Float64Array(m.n);
    m.colors=new Uint8ClampedArray(m.points.length);
    m.parcels=new Uint8ClampedArray(m.points.length);
    m.boundaries=[];
    const xyz=new Float32Array(m.points.length);
    let best=-Infinity;
    target.max=m.n-1;
    for(let i=0;i<m.n;i++){
      const j=3*i;
      if(direction){
        const p=unit(triple(m.points,i));
        const cos=p.reduce((s,x,k)=>s+x*direction[k],0);
        if(cos>best){best=cos;target.value=i}
      }
      const key=m.keys[j+m.winner[i]];
      m.parcels.set(icoParcels[key][1],j);
      if(m.keys[j]!==m.keys[j+1]||m.keys[j]!==m.keys[j+2])m.boundaries.push(i);
      let value=0;
      for(let k=j;k<j+3;k++)value+=m.values[k]*m.weights[k];
      m.thickness[i]=value;
      const palette=[[37,91,128],[100,178,180],[245,230,190],[237,144,83],[181,53,32]];
      const x=Math.min(4,Math.max(0,value*4/5)),t=Math.min(3,Math.floor(x));
      for(let k=0;k<3;k++)m.colors[j+k]=palette[t][k]+(x-t)*(palette[t+1][k]-palette[t][k]);
      xyz.set([-m.wm[j+1]+10,m.wm[j+2],-m.wm[j]-34],j);
    }
    if(+target.value>=m.n)target.value=0;
    model=m;
    views[1]=corticalRenderer(wm,xyz,m.faces);
    views.length=2;
    updateGrid();
  }
  function updateGrid(){
    const xyz=new Float32Array(model.points.length);
    for(let i=0;i<model.n;i++){
      const p=triple(model.points,i);
      const [x,y,z]=$('icoShape').value==='flat'?p:unit(p).map(v=>v*100);
      xyz.set([-y,z,-x],i*3);
    }
    views[0]=corticalRenderer(grid,xyz,model.faces);
  }
  function updatePair(){
    const m=model,data=icoPairData[m.ld];
    m.second={
      xyz:decode(data.xyz,Float32Array),
      nodes:decode(data.nodes,Uint32Array),
      weights:decode(data.weights,Float32Array)
    };
    const points=m.second.xyz,xyz=new Float32Array(points.length);
    for(let j=0;j<xyz.length;j+=3)xyz.set([-points[j+1]+3,points[j+2]+5,-points[j]-4],j);
    views[2]=corticalRenderer(inflated,xyz,m.faces);
  }
  function pairReadout(m,id){
    const fmt=p=>'XYZ ('+p.map(x=>x.toFixed(2)).join(', ')+')';
    for(const [name,source,xyz] of [['A',m,m.wm],['B',m.second,m.second.xyz]]){
      const weights=triple(source.weights,id);
      const cells=triple(source.nodes,id).map((node,i)=>
        '<span style="--share:'+100*weights[i]+'%"><b>'+node+'</b>'+weights[i].toFixed(4)+'</span>');
      $('pairSource'+name).innerHTML=fmt(triple(xyz,id))+'<br>Source IDs · weights<div>'+cells.join('')+'</div>';
    }
    const key=m.keys[3*id+m.winner[id]];
    $('pairResult').textContent='Shared vertex '+id;
    $('pairValue').textContent=isParcel()?icoParcels[key][0]+' · '+key:
      $('icoDisplay').value==='0'?m.thickness[id].toFixed(4)+' mm thickness on both surfaces':'Same neighbors on both surfaces';
    const neighbors=[...views[1].near[id]].sort((a,b)=>a-b);
    $('pairNeighbors').replaceChildren('Neighbors',...neighbors.map(n=>{
      const button=document.createElement('button');
      button.textContent=n;
      button.onclick=()=>{target.value=n;direction=null;inspect()};
      return button;
    }));
    $('pairCommand').textContent='cargo run --release --example map_pair -- fixtures/SUMA '+m.ld+' '+id;
    example('map_pair','fixtures/SUMA '+m.ld+' '+id);
    if($('rust').textContent!==icoPairCode.rs){
      code('c',icoPairCode.c);
      code('rust',icoPairCode.rs);
    }
    facts([['A input','151,390'],['B input','198,812'],['Each output',m.n.toLocaleString('en-US')]]);
    $('detail').textContent='Use one linear_icosahedron, then call map_surface separately for each registered sphere. Apply each row with position_to_std to its own geometry. Both outputs reuse target.faces.';
    $('note').textContent='The browser shows Rust results. At LD 60, SUMA and Rust sometimes pick adjacent triangles near an edge of the LD 141 mesh. The largest coordinate difference on this pair was under 0.000036 mm.';
  }
  function draw(){
    if(queued)return;
    queued=true;
    requestAnimationFrame(()=>{
      queued=false;
      if(step!==12||$('icoLesson').hidden||!model)return;
      const seed=model.seed;
      const pair=paired();
      if(pair&&!model.second)return;
      for(const i of pair?[1,2]:[0,1]){
        const hidden=views[i].render({...cameras[cameraIndex(i)],drag,seed,zoom,
          mode:i?+$('icoDisplay').value:3,colors:isParcel()?model.parcels:model.colors});
        const caption=$(['icoGridCaption','icoWmCaption','icoInflatedCaption'][i]);
        const label=pair?'LD '+model.ld:(i?'smoothwm':'LD '+model.ld);
        caption.textContent=label+' · ID '+seed+(hidden?' · hidden':'');
      }
    });
  }
  // Unfold the selected native triangle at its measured edge lengths.
  function triangle([ab,bc,ca],weights,keys,winner){
    const x=(ab*ab+ca*ca-bc*bc)/(2*ab),height=Math.sqrt(Math.max(0,ca*ca-x*x));
    const p=[[0,0],[ab,0],[x,-height]];
    const lo=Math.min(0,x),hi=Math.max(ab,x),scale=Math.min(230/(hi-lo),151/height);
    const xy=p.map(([a,b])=>[150+(a-(lo+hi)/2)*scale,112+(b+height/2)*scale]);
    const hit=[0,1].map(k=>xy.reduce((sum,v,i)=>sum+weights[i]*v[k],0));
    const parts=xy.map((a,i)=>{
      const b=xy[(i+1)%3];
      return '<polygon points="'+[a,b,hit].join(' ')+'" fill="#148491" fill-opacity="'+(.09+.65*weights[(i+2)%3])+'" stroke="#3e7379" stroke-width="1.2"/>';
    });
    xy.forEach(([x,y],i)=>{
      const selected=isParcel()&&i===winner;
      const fill=isParcel()?'rgb('+icoParcels[keys[i]][1].join(',')+')':'#135664';
      if(selected)parts.push('<line x1="'+x+'" y1="'+y+'" x2="'+hit[0]+'" y2="'+hit[1]+'" stroke="#ce4016" stroke-width="2.5"/>');
      parts.push('<circle cx="'+x+'" cy="'+y+'" r="'+(selected?8:5)+'" fill="'+fill+'" stroke="'+(selected?'#ce4016':'#135664')+'" stroke-width="'+(selected?3:1)+'"/><text x="'+x+'" y="'+(y+(i===2?-12:20))+'" text-anchor="middle" font-size="14" font-weight="600" fill="#135664">'+'ABC'[i]+'</text>');
    });
    parts.push('<circle cx="'+hit[0]+'" cy="'+hit[1]+'" r="7" stroke="white" stroke-width="2.5" fill="#ce4016"/>');
    $('icoTriangle').innerHTML=parts.join('');
  }
  function inspect(){
    if(paired()&&!model.second)return;
    const m=model,id=+target.value;
    if(!target.value||!Number.isInteger(id)||id<0||id>=m.n){target.value=m.seed??0;return}
    m.seed=id;
    if(!direction)direction=unit(triple(m.points,id));
    const w=triple(m.weights,id),ids=triple(m.nodes,id),v=triple(m.values,id);
    const labels=isParcel(),keys=triple(m.keys,id),win=m.winner[id],key=keys[win];
    if(!paired())triangle(triple(m.lengths,id),w,keys,win);
    const count=m.n.toLocaleString('en-US'),faces=(m.faces.length/3).toLocaleString('en-US');
    $('icoCounts').textContent='LD '+m.ld+' · '+count+' target vertices · '+faces+' triangles';
    const mm=m.thickness[id].toFixed(4);
    $('icoBoundary').hidden=!labels;
    $('icoBoundary').disabled=m.boundaries.length<2&&m.boundaries[0]===id;
    if(paired()){
      pairReadout(m,id);
      draw();
      return;
    }
    $('icoResult').textContent='Target '+id+' · '+(labels?'parcel '+key:mm+' mm');
    $('icoPosition').textContent='XYZ ('+triple(m.wm,id).map(x=>x.toFixed(2)).join(', ')+')';
    $('icoParcel').hidden=!labels;
    $('icoParcel').textContent=icoParcels[key][0];
    $('icoRule').textContent=labels?
      'Corner '+'ABC'[win]+' has the largest weight. Copy its key from native node '+ids[win]+'. '+(keys.every(k=>k===key)?'All three labels agree. Try another boundary.':'Each corner competes individually, even when two share a label.'):
      'Each weight is the fraction of the triangle’s area opposite that corner. Apply it to thickness in mm and to each smoothwm coordinate.';
    $('icoColumn').textContent=labels?'Parcel key':'Thickness';
    $('icoAction').textContent=labels?'Nearest':'Weighted';
    $('icoRows').innerHTML=ids.map((node,i)=>{
      const swatch='<span class="parcelChip" style="background:rgb('+icoParcels[keys[i]][1].join(',')+')"></span>';
      const value=labels?swatch+keys[i]:v[i].toFixed(4);
      const action=labels?(i===win?'Copy':'—'):(v[i]*w[i]).toFixed(4);
      return '<tr class="'+(labels&&i===win?'chosenCorner':'')+'"><td><b>'+'ABC'[i]+'</b>'+node+'</td><td style="--weight:'+100*w[i]+'%">'+w[i].toFixed(4)+'</td><td>'+value+'</td><td>'+action+'</td></tr>';
    }).join('');
    $('icoFooter').textContent=labels?'Target':'Total';
    $('icoKey').textContent=labels?key:'';
    $('icoTotal').textContent=labels?'← '+'ABC'[win]:mm;
    $('icoCommand').textContent='MapIcosahedron -spec teaching_lh.spec -ld '+m.ld+(labels?' -NN_dset_map '+parcelFile+' -prefix parcels.':' -dset_map lh.thickness.gii.dset -prefix lesson.')+m.ld+'.';
    $('icoTransfer').textContent=labels?
      'Use position_to_std for smoothwm and nearest_to_std for the annotation. SUMA puts the first maximum-weight corner in slot zero. With mode 1, SUMA_morphDsetToStd copies that node’s value. No label averaging or global XYZ search is involved.':
      'Use position_to_std for smoothwm and interpolate_to_std for thickness. Mode 0 of SUMA_morphDsetToStd applies the same weights to a continuous column. Switch Cortex to Parcellation to try nearest neighbor.';
    facts([['LD',m.ld],['Vertices',count],['Faces',faces]]);
    $('detail').textContent='Each face becomes LD² triangles. A closed icosahedral grid has 20 × LD² faces and 10 × LD² + 2 vertices.';
    $('note').textContent=labels?
      'All 36,002 LD 60 parcel keys match the saved AFNI annotation. NimlDataset reads the integer column directly. The file pads its label table with repeated zero keys, so the display uses the first name for zero.':
      'map_surface uses SUMA’s sphere center fit by default and tests rays against candidate faces. At LD 60 all 36,002 native ID triples agree with the saved AFNI .MI.1D file. Weights differ slightly.';
    icoPrograms(m.ld,id,labels,labels?parcelFile:'lh.thickness.gii.dset');
    draw();
  }
  function render(){
    const pair=paired();
    $('icoSingle').setAttribute('aria-current',String(!pair));
    $('icoPair').setAttribute('aria-current',String(pair));
    $('icoPipeline').dataset.pair=String(pair);
    for(const name of ['icoGridFigure','icoTriangleFigure','icoInspect','icoShapeGroup','icoSingleExplanation'])$(name).hidden=pair;
    for(const name of ['icoInflatedFigure','pairSourceA','pairInfo','pairExplanation'])$(name).hidden=!pair;
    $('icoWmTitle').textContent=pair?'A · Native smoothwm':'3 · Transfer to cortex';
    $('icoHint').textContent=pair?
      'Click either cortex to mark the same standard ID on both. Drag to rotate together. A dashed circle marks a hidden point.':
      'Click either mesh to pick a target. Drag to rotate. Orange marks the selected point. A dashed circle means it’s hidden.';
    if(pair)$('lessonText').textContent='Map native smoothwm (151,390 vertices) and LD 141 inflated (198,812 vertices) onto one standard mesh. Pick a point to see how two different source triangles produce the same standard ID.';
    if(pair&&typeof icoPairData==='undefined'){
      if(loadingPair)return;
      loadingPair=true;
      $('icoCounts').textContent='Loading the second surface…';
      const script=document.createElement('script');
      script.src='pair-data.js?v=teaching2';
      script.onload=()=>{if(step===12&&paired())render()};
      script.onerror=()=>{loadingPair=false;$('icoCounts').textContent='Could not load pair-data.js. Reset to retry.'};
      document.head.append(script);
      return;
    }
    if(typeof icoMaps==='undefined'){
      if(loading)return;
      loading=true;
      $('icoCounts').textContent='Loading the standard grids…';
      const script=document.createElement('script');
      script.src='icosahedron-data.js?v=teaching2';
      script.onload=()=>{if(step===12&&!$('icoLesson').hidden)render()};
      script.onerror=()=>{loading=false;$('icoCounts').textContent='Could not load icosahedron-data.js. Reset to retry.'};
      document.head.append(script);
      return;
    }
    if(model?.ld!==+depth.value)updateModel(+depth.value);
    if(pair&&!model.second)updatePair();
    inspect();
  }
  depth.oninput=render;
  target.onchange=()=>{if(model){direction=null;inspect()}};
  target.onkeydown=e=>{if(e.key==='Enter')target.blur()};
  $('icoShape').oninput=()=>{if(model){updateGrid();draw()}};
  $('icoDisplay').oninput=()=>{if(model)inspect()};
  $('icoBoundary').onclick=()=>{
    if(!model)return;
    const {boundaries,seed}=model;
    // Prefer parcels on the visible side, retaining the user's rotation.
    const visible=new Set(wm.pickIDs);
    const candidates=boundaries.filter(i=>i!==seed&&visible.has(i));
    const ids=candidates.length?candidates:boundaries;
    target.value=ids.find(i=>i>seed)??ids[0]??seed;
    direction=null;
    inspect();
  };
  $('icoZoom').onclick=()=>{
    zoom=zoom===1?4:1;
    $('icoZoom').setAttribute('aria-pressed',zoom===4);
    draw();
  };
  $('icoReset').onclick=()=>{
    zoom=1;$('icoZoom').setAttribute('aria-pressed',false);
    cameras[0]={yaw:Math.PI,pitch:0};cameras[1]={yaw:0,pitch:0};
    direction=null;depth.value='60';target.value='31731';$('icoShape').value='sphere';$('icoDisplay').value='0';
    if(model?.ld===60)updateGrid();
    render();
  };
  [grid,wm,inflated].forEach((canvas,index)=>{
    const i=cameraIndex(index);
    canvas.onpointerdown=e=>{
      canvas.setPointerCapture(e.pointerId);
      drag={x:e.clientX,y:e.clientY,...cameras[i]};
    };
    canvas.onpointermove=e=>{
      if(!drag)return;
      const dx=e.clientX-drag.x,dy=e.clientY-drag.y;
      if(!drag.moved&&Math.hypot(dx,dy)<4)return;
      drag.moved=true;
      cameras[i]={yaw:drag.yaw+dx*.009,pitch:drag.pitch+dy*.009};
      draw();
    };
    canvas.onpointercancel=()=>{drag=null;draw()};
    canvas.onpointerup=e=>{
      const moved=drag?.moved;drag=null;
      if(moved){draw();return}
      const r=canvas.getBoundingClientRect();
      const x=Math.floor((e.clientX-r.left)*canvas.width/r.width),y=Math.floor((e.clientY-r.top)*canvas.height/r.height);
      const id=canvas.pickIDs?.[y*canvas.width+x];
      if(id>=0){target.value=id;direction=null;inspect()}
    };
    canvas.onkeydown=e=>{
      if(!e.key.startsWith('Arrow'))return;
      e.preventDefault();const c=cameras[i];
      c.yaw+=e.key==='ArrowLeft'?-.15:e.key==='ArrowRight'?.15:0;
      c.pitch+=e.key==='ArrowUp'?-.15:e.key==='ArrowDown'?.15:0;draw();
    };
  });
  const resize=new ResizeObserver(draw);
  resize.observe(grid);
  resize.observe(wm);
  render.parcelExample=()=>{
    direction=null;
    depth.value='60';
    target.value='4058';
    $('icoDisplay').value='4';
  };
  return render;
})();

function icoPrograms(ld,id,labels,file){
  const dir='fixtures/SUMA';
  const c=`if (chdir("${dir}")) return 1;
int ld = ${ld}, v = ${id}, status = 1;
SUMA_SurfaceObject *ico = NULL, *out = NULL;
SUMA_MorphInfo *map = NULL;
SUMA_M2M_STRUCT *m2m = NULL;
SUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;
SUMA_DSET *mapped = NULL;
SUMA_SurfaceObject *sphere = SUMA_Load_Surface_Object(
    "lh.sphere.reg.gii", SUMA_GIFTI,
    SUMA_FF_NOT_SPECIFIED, NULL);
SUMA_SurfaceObject *wm = SUMA_Load_Surface_Object(
    "lh.smoothwm.gii", SUMA_GIFTI,
    SUMA_FF_NOT_SPECIFIED, NULL);
SUMA_DSET *ds = SUMA_LoadDset_s(
    "${file}", &fmt, 0);
if (!sphere || !wm || !ds ||
    sphere->N_Node != wm->N_Node ||
    SDSET_VECLEN(ds) != wm->N_Node) goto done;
if (!SUMA_SurfaceMetrics_eng(sphere, "EdgeList",
        NULL, 0, SUMAg_CF->DsetList) ||
    !SUMA_SurfaceMetrics_eng(wm, "EdgeList",
        NULL, 0, SUMAg_CF->DsetList) ||
    !SUMA_SurfaceMetrics_eng(sphere, "MemberFace",
        NULL, 0, SUMAg_CF->DsetList) ||
    !SUMA_SetSphereParams(sphere, 0.1)) goto done;

// Linear subdivisions, flat target, radius 100.
ico = SUMA_CreateIcosahedron(100, ld, NULL, "n", 0);
if (!ico || v >= ico->N_Node) goto done;
map = SUMA_MapSurface(ico, sphere, 0, NULL);
if (!map) goto done;
for (int k = 3*v; k < 3*v+3; k++)
    printf("%d %.7f\\n", map->ClsNodes[k],
           map->Weight[k]);

// Always weight coordinates. ${labels?"Copy a single label.":"Weight thickness too."}
out = SUMA_morphToStd(wm, map, YUP);
m2m = SUMA_MorphInfo2M2M(map);
if (!out || !m2m) goto done;
mapped = SUMA_morphDsetToStd(ds, m2m, ${labels?1:0});
if (!mapped) goto done;
int row = SUMA_GetNodeRow_FromNodeIndex_s(
    mapped, v, ico->N_Node - 1);
if (row < 0) goto done;
float *p = out->NodeList + 3*v;
// Restore GIfTI file XYZ for this pair.
printf("%g %g %g · ${labels?'parcel %.0f':'%g mm'}\\n", -p[0], -p[1], p[2],
       SUMA_GetDsetValInCol2(mapped, 0, row));
status = 0;
done:
if (mapped) SUMA_FreeDset(mapped);
if (ds) SUMA_FreeDset(ds);
if (m2m) SUMA_FreeM2M(m2m);
if (out) SUMA_Free_Surface_Object(out);
if (map) SUMA_Free_MorphInfo(map);
if (ico) SUMA_Free_Surface_Object(ico);
if (sphere) SUMA_Free_Surface_Object(sphere);
if (wm) SUMA_Free_Surface_Object(wm);
return status;`;
  const imports=`use afni_core::icosahedron::{
    linear_icosahedron, map_surface,
};
use afni_io::adapt::surface_to_core;
${labels?'use afni_io::array::TypedArray;\nuse afni_io::dset::NimlDataset;':'use afni_io::dset::DatasetReader;'}
use afni_io::surface_io::read_surface;
use std::path::Path;`;
  const column=labels?`let ds = NimlDataset::read(
    dir.join("${file}"))?;
let Some(TypedArray::Int32(keys)) =
    ds.data.columns.first() else {
    return Err("expected integer parcel keys".into());
};
if ds.rows() != n ||
    (0..n).any(|i| ds.node_for_row(i) != Some(i as u32))
{
    return Err("check label order".into());
}`:`let ds = DatasetReader::open(
    dir.join("${file}"))?.load()?;
let values = ds.extract_float_brick(0)?;
if values.len() != n ||
    (0..n).any(|i| ds.dataset().sample_for_row(i)
        != Some(i as u32))
{
    return Err("check thickness order".into());
}`;
  const transfer=labels?`let key = row.nearest_to_std(keys)?;
println!("{xyz:?} · parcel {key}");`:`let thickness = row.interpolate_to_std(&values)?;
println!("{xyz:?} · {thickness:.6} mm");`;
  const rust=`let dir = Path::new("${dir}");
let ld = ${ld};
let v = ${id};
let sphere = read_surface(
    dir.join("lh.sphere.reg.gii"))?;
let wm = read_surface(dir.join("lh.smoothwm.gii"))?;
let n = sphere.n_vertices();
if wm.n_vertices() != n || wm.faces != sphere.faces {
    return Err("check the native domain".into());
}

${column}

let ico = linear_icosahedron(ld)?;
let map = map_surface(&ico, &surface_to_core(&sphere)?)?;
let row = map.get(v).ok_or("invalid target")?;
for i in 0..3 {
    println!("{} {:.7}", row.nodes()[i], row.weights()[i]);
}

let xyz = row.position_to_std(&wm.vertices)?;
${transfer}`;
  surfacePrograms('map_icosahedron',c,imports,rust,'#include <unistd.h>\n');
  example('map_icosahedron',dir+' '+ld+(labels?' --labels ':' ')+id);
}
