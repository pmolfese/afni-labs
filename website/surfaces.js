'use strict';
const meshRoot=dataPath+'surface/';
const nodeFiles=fixtures.filter(item=>item.path.startsWith('surface/'));
const meshOptions=['nodeData','vertexCol','method','vertex','rings','radius','coordX','coordY','coordZ'];
nodeFiles.forEach((item,id)=>$('nodeData').add(new Option(item.path.split('/')[1],id)));
$('nodeData').value='2';
function setColumns(){
  const file=nodeFiles[+$('nodeData').value],previous=+$('vertexCol').value;
  $('vertexCol').replaceChildren(...file.bricks.map((b,i)=>new Option(i+' · '+b.label,i)));
  $('vertexCol').value=String(Math.min(previous,file.bricks.length-1));
}
setColumns();
for(const key of meshOptions)$(key).oninput=()=>{
  if(key==='nodeData')setColumns();
  if(key==='method'&&step===11)history.replaceState(null,'','#lesson-12-'+$('method').value);
  renderLesson();
};
function surfaceControls(index){
  const data=index===9||index===10,search=index===11,method=$('method').value;
  const xyz=search&&method==='xyz';
  const real=$('domain').value==='lh';
  $('domainGroup').hidden=index<9;
  $('surfaceLab').hidden=index<9||real;
  $('corticalLab').hidden=index<9||!real;
  for(const key of ['measure','corticalSeed'])$(key+'Group').hidden=index<9||!real;
  for(const key of ['corticalMethod','corticalLimit','searchState'])$(key+'Group').hidden=!search||!real;
  const visible={nodeData:data,vertexCol:data,vertex:data||(search&&!xyz),method:search,
    rings:search&&method==='rings',radius:search&&method==='mm',coordX:xyz,coordY:xyz,coordZ:xyz};
  for(const key of meshOptions)$(key+'Group').hidden=real||!visible[key];
}
const camera={yaw:-.49,pitch:.24};
let scene;
function selectVertex(id){
  if(scene.query){
    for(const [axis,k] of ['coordX','coordY','coordZ'].entries())$(k).value=Math.round(scene.a[id][axis]);
  }else $('vertex').value=id;
  renderSurface();
}
function paintMesh(canvas,vertices,other){
  const ctx=canvas.getContext('2d'),w=canvas.width,h=canvas.height;
  const ca=Math.cos(camera.yaw),sa=Math.sin(camera.yaw),cb=Math.cos(camera.pitch),sb=Math.sin(camera.pitch);
  function rotate([x,y,z]){
    const u=ca*x+sa*z,d=ca*z-sa*x;
    return [u,cb*y-sb*d,sb*y+cb*d];
  }
  const [qx,qy]=scene.query?rotate(scene.query):[0,0];
  const scale=Math.min(4.55,(w/2-18)/Math.abs(qx),(h/2-18)/Math.abs(qy));
  function project(vertex){
    const [u,v,z]=rotate(vertex);
    return [w/2+scale*u,h/2-scale*v,z];
  }
  const points=vertices.map(project),faces=scene.faces;
  canvas.picks=points;
  ctx.clearRect(0,0,w,h);
  ctx.lineJoin='round';
  function circle(p,r,color,outline){
    ctx.beginPath();ctx.arc(p[0],p[1],r,0,Math.PI*2);ctx.fillStyle=color;ctx.fill();
    if(outline){ctx.strokeStyle=outline;ctx.lineWidth=3;ctx.stroke()}
  }
  const depth=f=>points[f[0]][2]+points[f[1]][2]+points[f[2]][2];
  for(const f of [...faces].sort((a,b)=>depth(a)-depth(b))){
    const [a,b,c]=f.map(i=>points[i]),z=depth(f)/3;
    ctx.beginPath();ctx.moveTo(a[0],a[1]);ctx.lineTo(b[0],b[1]);ctx.lineTo(c[0],c[1]);ctx.closePath();
    if(z>0){
      const light=Math.round(208+z*.67-(a[1]+b[1]+c[1]-840)*.025);
      ctx.fillStyle='rgba('+(light-15)+','+(light+1)+','+light+',.84)';
      ctx.fill();
    }
    ctx.lineWidth=2;
    ctx.strokeStyle=z<0?'#68898752':'#668485bd';ctx.stroke();
  }
  const chosen=scene.seed;
  for(const id of points.map((_,i)=>i).sort((a,b)=>points[a][2]-points[b][2])){
    const p=points[id];
    if(id===chosen)continue;
    ctx.globalAlpha=p[2]<0?.38:1;
    const color=scene.colors[id];
    circle(p,p[2]<0?7:10,color||'#f8f7f2',color?'#fff':'#82908f');
  }
  ctx.globalAlpha=1;
  function label(id,text,color){
    const p=points[id],x=p[0]+(p[0]>w/2?-59:59),y=p[1]+(p[1]>h/2?-31:31);
    circle(p,15,color,'white');
    ctx.font='600 23px Menlo, monospace';ctx.textAlign='center';ctx.textBaseline='middle';
    const width=ctx.measureText(text).width+22;
    ctx.fillStyle=color;ctx.beginPath();ctx.roundRect(x-width/2,y-19,width,38,8);ctx.fill();
    ctx.fillStyle='white';ctx.fillText(text,x,y);
  }
  if(other&&scene.near!==chosen)label(scene.near,String(scene.near),'#166370');
  label(chosen,String(chosen),'#c8421b');
  if(scene.query){
    const [x,y]=project(scene.query),q=points[chosen];
    ctx.strokeStyle='#243130';ctx.lineWidth=3;ctx.setLineDash([6,5]);ctx.beginPath();
    ctx.moveTo(x,y);ctx.lineTo(q[0],q[1]);ctx.stroke();ctx.setLineDash([]);
    ctx.beginPath();ctx.moveTo(x-13,y);ctx.lineTo(x+13,y);ctx.moveTo(x,y-13);ctx.lineTo(x,y+13);ctx.stroke();
  }
}
function drawSurface(){
  paintMesh($('meshA'),scene.a,false);
  if(scene.b)paintMesh($('meshB'),scene.b,true);
}
$('resetSurface').onclick=()=>{camera.yaw=-.49;camera.pitch=.24;drawSurface()};
for(const canvas of [$('meshA'),$('meshB')]){
  let drag;
  canvas.onpointerdown=e=>{
    canvas.setPointerCapture(e.pointerId);
    drag={x:e.clientX,y:e.clientY,...camera};
  };
  canvas.onpointermove=e=>{
    if(!drag)return;
    const x=e.clientX-drag.x,y=e.clientY-drag.y;
    if(Math.hypot(x,y)<4&&!drag.moved)return;
    drag.moved=true;
    camera.yaw=drag.yaw+x*.011;camera.pitch=drag.pitch+y*.011;drawSurface();
  };
  canvas.onpointercancel=()=>{drag=null};
  canvas.onpointerup=e=>{
    const click=drag&&!drag.moved;drag=null;
    if(!click)return;
    const r=canvas.getBoundingClientRect(),x=(e.clientX-r.left)*canvas.width/r.width,y=(e.clientY-r.top)*canvas.height/r.height;
    let choice=-1,best=40;
    canvas.picks.forEach(([u,v,z],id)=>{
      const d=Math.hypot(u-x,v-y)+(z<0?5:0);
      if(d<best){best=d;choice=id}
    });
    if(choice>=0)selectVertex(choice);
  };
}
const cells=icoMesh.asc.map((_,id)=>{
  const btn=tag('button',String(id));btn.onclick=()=>selectVertex(id);$('vertexGrid').append(btn);return btn;
});
function nearestPoint(point){
  // Match the C float subtraction, distance and first-index tie break.
  let best=Infinity,id=-1;
  icoMesh.asc.forEach((v,i)=>{
    const d=Math.fround(Math.hypot(...v.map((x,k)=>Math.fround(Math.fround(x)-point[k]))));
    if(d<best){id=i;best=d}
  });
  return [id,best];
}
$('domain').oninput=renderLesson;
function renderSurface(){
  if($('domain').value==='lh')return renderCortical();
  const mapping=step===10,search=step===11,method=$('method').value;
  const query=search&&method==='xyz'?['coordX','coordY','coordZ'].map(id=>+$(id).value):null;
  const [seed,distance]=query?nearestPoint(query):[+$('vertex').value,null];
  const file=nodeFiles[+$('nodeData').value],col=+$('vertexCol').value;
  const brick=file.bricks[col],row=file.ids.indexOf(seed);
  const near=surfaceLab.nearest[seed],limit=method==='rings'?+$('rings').value:+$('radius').value;
  const ids=search?(query?[seed]:surfaceLab.hits[method+'-'+limit][seed]):file.ids;
  const value=v=>{const r=file.ids.indexOf(v);return r<0?'missing':String(brick.values[r])};
  const xyz=p=>'('+p.map(x=>x.toFixed(1)).join(', ')+')';
  const colors=icoMesh.asc.map((_,i)=>ids.includes(i)?'#167080':null);
  scene={a:mapping||query?icoMesh.asc:icoMesh.gii,b:mapping?icoMesh.mirror:null,
    faces:mapping||query?icoMesh.ascFaces:icoMesh.faces,seed,near,colors,query};
  $('paired').hidden=$('mapReadout').hidden=!mapping;$('vertexInspector').hidden=mapping;
  for(const key of ['rings','radius','vertex','coordX','coordY','coordZ'])
    $(key+'Value').textContent=$(key).value+(key==='radius'?' mm':'');
  cells.forEach((btn,id)=>{
    btn.className=colors[id]?'stored':'';
    btn.setAttribute('aria-pressed',seed===id);
    btn.title='Vertex '+id+' · '+(search?(ids.includes(id)?'in search':'outside search'):value(id));
  });
  $('meshHint').textContent='Drag to rotate · Click a vertex';
  if(search){
    $('surfLabel').textContent=query?'ico.asc · Mesh XYZ':'ico_ascii.gii · 80 triangles';
    $('captionA').textContent=query?'Query '+xyz(query):'Seed '+seed+' · File XYZ '+xyz(scene.a[seed]);
    $('meshLegend').textContent=query?'Cross = query · Orange = nearest vertex':'Orange = seed · Teal = neighbors · Pale = outside';
    $('vertexHeading').textContent=query?'Nearest vertex '+seed:ids.length+' vertices found';
    $('vertexInfo').textContent=query?'Distance '+distance.toFixed(3)+' mm. Click an ID to move the query near that vertex.':'The highlighted set includes the seed. Click any ID to start there.';
    facts(query?[['Vertex',seed],['Distance',distance.toFixed(3)+' mm']]:[['Seed',seed],['Neighbors',ids.length-1],['Total',ids.length]]);
    $('detail').textContent=query?'Closest XYZ '+xyz(scene.a[seed]):'IDs · '+ids.join(', ');
    $('note').textContent=query?'The query uses the coordinate frame of ico.asc. SUMA searches a bounded segment. For 42 vertices, a linear scan in Rust is enough. Ties go to the first index.':
      method==='rings'?'Rings count edge crossings. SUMA_NodeNeighborMask excludes the seed, so the C loop adds it explicitly. Rust includes it in within_rings().':
      'Both searches follow mesh edges. SUMA propagates distances in layers. Rust uses Dijkstra’s algorithm. The sets agree on this fixture, but can differ on irregular meshes.';
    searchCode(seed,method,limit,query);
  }else{
    $('surfLabel').textContent=mapping?'ico_states.spec · Shared vertex IDs':'ico_ascii.gii · 42 vertices / 80 triangles';
    $('meshLegend').textContent=mapping?'Orange = same ID · Teal label = closest XYZ':'Orange = selected · Teal = stored · Pale = missing';
    $('captionA').textContent=mapping?'smoothwm · '+seed+' · '+xyz(scene.a[seed]):'Vertex '+seed+' · File XYZ '+xyz(scene.a[seed]);
    $('captionB').textContent='mirrored · '+seed+' · '+xyz(icoMesh.mirror[seed]);
    if(mapping){
      const describe=id=>file.ids.includes(id)?'value '+value(id):'no stored row';
      $('sharedValue').textContent='Shared ID '+seed+' → '+describe(seed);
      $('nearestValue').textContent='Nearest XYZ on target · ID '+near+' → '+describe(near);
    }
    $('vertexHeading').textContent='Vertex '+seed+(row<0?' · No row':' → Row '+row);
    $('vertexInfo').textContent=row<0?'No value is stored here. Selecting vertex 0 shows a stored row even when its value is zero.':
      'Column '+col+' · '+brick.label+' = '+value(seed)+'. Choose another vertex to look up its stored row.';
    facts(mapping?[['Source ID',seed],['Target ID',seed],['Nearest XYZ',near]]:[['Vertices',42],['Rows',file.ids.length],['Columns',file.bricks.length]]);
    $('detail').textContent=mapping?'Column '+col+' · '+brick.label+' · '+(row<0?'No row for vertex '+seed:'Row '+row+' has value '+value(seed)+' in both states'):
      'Vertex '+seed+' · '+(row<0?'No stored value':'Row '+row+' · '+brick.label+' = '+value(seed));
    $('note').textContent=mapping?'LocalDomainParent links the target to ico.asc. The indexed triangles also match. Reuse the same vertex ID for node data. Equal vertex counts alone cannot establish correspondence on another mesh.':
      'NIML INDEX_LIST or GIfTI NODE_INDEX maps rows to vertices. Dense data can use implicit order. SUMA needs the maximum index (41) for that fallback. The viewer shows file XYZ. SUMA flips X and Y on loading this GIfTI mesh, preserving vertex IDs.';
    if(mapping)mapCode(seed,file,col);else dataCode(seed,file,col);
  }
  drawSurface();
}

function surfacePrograms(name,c,imports,rs,includes=''){
  const indent=s=>s.split('\n').map(line=>line?'    '+line:'').join('\n');
  code('c','#include "SUMA_suma.h"\n#include <stdio.h>\n'+includes+
    '\nint main(int argc, char **argv) {\n    static char FuncName[] = "'+name+'";\n    SUMA_STANDALONE_INIT;\n'+indent(c)+'\n}');
  code('rust',imports+'\nuse std::error::Error;\n\nfn main() -> Result<(), Box<dyn Error>> {\n'+indent(rs)+'\n    Ok(())\n}');
}
const surfaceRoot=(root)=>'#define DIR "'+root+'"\n';
const rsRoot=(root)=>'const DIR: &str = "'+root+'";\n';
const meshImports='use afni_io::surface_io::read_surface;';
const dataImports='use afni_io::dset::{DatasetReadOptions, DatasetReader};';
function cMesh(asc,root=meshRoot,name=asc?'ico.asc':'ico_ascii.gii'){
  return surfaceRoot(root)+'char path[] = DIR "' +name+'";\nSUMA_SurfaceObject *so = SUMA_Load_Surface_Object(\n    path, '+(asc?'SUMA_FREE_SURFER, SUMA_ASCII':'SUMA_GIFTI, SUMA_FF_NOT_SPECIFIED')+', NULL);\nif (!so) return 1;\n';
}
function rsMesh(asc,root=meshRoot,name=asc?'ico.asc':'ico_ascii.gii'){
  return rsRoot(root)+'let mesh = read_surface(format!("{DIR}' +name+'"))?;\n';
}
function cData(file){
  return 'char data[] = DIR "'+file.path.split('/').at(-1)+'";\nSUMA_DSET_FORMAT fmt = SUMA_NO_DSET_FORMAT;\nSUMA_DSET *ds = SUMA_LoadDset_s(data, &fmt, 0);\n';
}
function rsData(file){
  return 'let data = format!("{DIR}'+file.path.split('/').at(-1)+'");\nlet opts = DatasetReadOptions { node_count: Some(n) };\nlet ds = DatasetReader::open_with_options(data, opts)?\n    .load()?;\n';
}
function dataCode(seed,file,col,{root=meshRoot,name='ico_ascii.gii'}={}){
  const c=cMesh(false,root,name)+cData(file)+
    'if (!ds) { SUMA_Free_Surface_Object(so); return 1; }\n'+
    'int row = SUMA_GetNodeRow_FromNodeIndex_s(\n    ds, '+seed+', so->N_Node - 1);\n'+
    'if (row < 0) puts("missing");\nelse printf("row %d, value %g\\n", row,\n    SUMA_GetDsetValInCol2(ds, '+col+', row));\n'+
    'SUMA_FreeDset(ds);\nSUMA_Free_Surface_Object(so);\nreturn 0;';
  const rs=rsMesh(false,root,name)+'let n = mesh.n_vertices();\n'+rsData(file)+
    'let map = ds.dataset().map();\nmatch map.row_for_sample('+seed+') {\n    Some(row) => {\n        let col = ds.dataset().column_at('+col+')?;\n        let v = col.values().get_f64(row).ok_or("value")?;\n        println!("row {row}, value {v}");\n    }\n    None => println!("missing"),\n}';
  surfacePrograms('surface_data',c,meshImports+'\n'+dataImports,rs);
  example('surface_data',root+name+' '+root+file.path.split('/').at(-1));
}
function mapCode(seed,file,col,root=meshRoot){
  const real=root!==meshRoot;
  const spec=real?'std.60.teaching_lh.spec':'ico_states.spec';
  const src=real?'std.smoothwm':'smoothwm',dst=real?'std.inflated':'mirrored';
  const c=surfaceRoot(root)+'char path[] = DIR "'+spec+'";\nSUMA_SurfSpecFile s = {0};\n'+
    'SUMA_SurfaceObject *a = NULL, *b = NULL;\nint status = 1;\nif (!SUMA_AllocSpecFields(&s)) return 1;\n'+
    'if (!SUMA_Read_SpecFile(path, &s)) goto done;\n'+
    'int src = -1, dst = -1;\nfor (int i = 0; i < s.N_Surfs; i++) {\n'+
    '    if (!strcmp(s.State[i], "'+src+'")) src = i;\n    if (!strcmp(s.State[i], "'+dst+'")) dst = i;\n}\n'+
    'if (src < 0 || dst < 0 ||\n    strcmp(s.LocalDomainParent[dst], s.SurfaceFile[src]))\n    goto done;\n'+
    'a = SUMA_Load_Spec_Surf(&s, src, NULL, 0);\nb = SUMA_Load_Spec_Surf(&s, dst, NULL, 0);\n'+
    'int v = '+seed+';\nif (!a || !b || a->N_Node != b->N_Node ||\n    v >= a->N_Node || a->N_FaceSet != b->N_FaceSet ||\n    memcmp(a->FaceSetList, b->FaceSetList,\n           3*a->N_FaceSet*sizeof(int))) goto done;\n'+
    cData(file)+'if (!ds) goto done;\nint row = SUMA_GetNodeRow_FromNodeIndex_s(\n    ds, v, a->N_Node - 1);\n'+
    'float *q = b->NodeList + 3*v;\nprintf("target %d: %g %g %g\\n", v, '+(real?'-q[0], -q[1]':'q[0], q[1]')+', q[2]);\n'+
    'if (row < 0) puts("missing");\nelse printf("%g\\n", SUMA_GetDsetValInCol2(ds, '+col+', row));\n'+
    'SUMA_FreeDset(ds);\nstatus = 0;\ndone:\nif (b) SUMA_Free_Surface_Object(b);\nif (a) SUMA_Free_Surface_Object(a);\nSUMA_FreeSpecFields(&s);\nreturn status;';
  const rs=rsRoot(root)+'let path = format!("{DIR}'+spec+'");\nlet states = Spec::read(&path)?.resolve(&path)?;\n'+
    'let src = states.iter().find(|s| s.state == "'+src+'")\n    .ok_or("source")?;\n'+
    'let dst = states.iter().find(|s| s.state == "'+dst+'")\n    .ok_or("target")?;\n'+
    'let parent = src.file().ok_or("parent")?;\nif dst.local_domain_parent.as_deref() != Some(parent) {\n    return Err("different domain".into());\n}\n'+
    'let a = read_surface(parent)?;\nlet b = read_surface(dst.file().ok_or("target")?)?;\nlet n = a.n_vertices();\n'+
    'if n != b.n_vertices() || a.faces != b.faces {\n    return Err("different topology".into());\n}\n'+rsData(file)+
    'let v = '+seed+'_u32;\nlet q = b.vertices.get(v as usize).ok_or("vertex")?;\nprintln!("target {v}: {q:?}");\n'+
    'let values = ds.extract_float_brick('+col+')?;\nmatch ds.dataset().map().row_for_sample(v) {\n    Some(r) => println!("{}", values[r]),\n    None => println!("missing"),\n}';
  surfacePrograms('surface_map',c,meshImports+'\nuse afni_io::spec::Spec;\n'+dataImports,rs,'#include <string.h>\n');
  example(real?'cortical_map':'surface_map',root+spec+(real?' '+root+file.path:''));
}
function searchCode(seed,method,limit,point,{root=meshRoot,name='ico_ascii.gii'}={}){
  if(point){
    const floats=point.map(v=>v+'.0').join(', ');
    const c=cMesh(true)+'float p[] = {'+floats+'};\nint segment[] = {0, so->N_Node - 1}, ids[3];\nfloat dist[3] = {0};\n'+
      '// The 200 mm bound covers this entire fixture.\nSUMA_Search_Min_Dist(p, so->NodeList, segment,\n    200.f, dist, ids);\nSUMA_Free_Surface_Object(so);\n'+
      'if (ids[0] < 0) return 1;\nprintf("%d %.6f\\n", ids[0], dist[0]);\nreturn 0;';
    const rs=rsMesh(true)+'let p: [f32; 3] = ['+floats+'];\nlet distance = |q: &[f32; 3]| {\n    (0..3).map(|i| f64::from(p[i] - q[i]).powi(2))\n        .sum::<f64>().sqrt() as f32\n};\n'+
      'let (id, d) = mesh.vertices.iter()\n    .map(distance).enumerate()\n    .min_by(|a, b| a.1.total_cmp(&b.1))\n    .ok_or("empty mesh")?;\nprintln!("{id} {d:.6}");';
    surfacePrograms('nearest',c,meshImports,rs);
    example('nearest',meshRoot+'ico.asc '+point.join(' '));
    return;
  }
  let c=cMesh(false,root,name)+'int seed = '+seed+';\n';
  let rs=rsMesh(false,root,name)+'let core = surface_to_core(&mesh)?;\nlet seed = '+seed+';\n';
  if(method==='rings'){
    c+='byte *mask = SUMA_NodeNeighborMask(so, seed, '+limit+', NULL);\nif (!mask) { SUMA_Free_Surface_Object(so); return 1; }\n'+
      'for (int v = 0; v < so->N_Node; v++)\n    if (v == seed || mask[v]) printf("%d ", v);\nSUMA_free(mask);\n';
    rs+='let ids = core.topology().within_rings(seed, '+limit+')?;\n';
  }else{
    c+='float radius = '+limit+'.0f;\nif (!SUMA_SurfaceMetrics_eng(so, "EdgeList", NULL,\n        0, SUMAg_CF->DsetList)) {\n    SUMA_Free_Surface_Object(so); return 1;\n}\n'+
      'SUMA_GET_OFFSET_STRUCT *off =\n    SUMA_Initialize_getoffsets(so->N_Node);\n'+
      'if (!off || !SUMA_getoffsets2(seed, so, radius,\n        off, NULL, 0)) {\n    if (off) SUMA_Free_getoffsets(off);\n    SUMA_Free_Surface_Object(so); return 1;\n}\n'+
      'for (int v = 0; v < so->N_Node; v++)\n    if (off->LayerVect[v] >= 0 &&\n        off->OffVect[v] <= radius) printf("%d ", v);\nSUMA_Free_getoffsets(off);\n';
    rs+='let mut search = core.searcher();\nlet mut ids: Vec<_> = search.within_distance(seed, '+limit+'.0)?\n    .into_iter().map(|(id, _)| id).collect();\nids.sort_unstable();\n';
  }
  surfacePrograms('vertex_search',c+'puts("");\nSUMA_Free_Surface_Object(so);\nreturn 0;',meshImports+'\nuse afni_io::adapt::surface_to_core;',rs+'println!("{ids:?}");');
  example('vertex_search',root+name+' '+method+' '+limit+(root===meshRoot?'':' '+seed));
}
