'use strict';

// Compute on the original float32 coordinates, independent of the screen projection.
function corticalNeighborhood(near,xyz,seed,limit,metric){
  const hits=new Uint8Array(near.length);
  const distance=new Map([[seed,0]]),front=new Set([seed]);
  while(front.size){
    let v,best=Infinity;
    for(const id of front){
      const d=distance.get(id);
      if(d<best){best=d;v=id}
    }
    front.delete(v);hits[v]=1;
    for(const id of near[v]){
      if(hits[id])continue;
      const i=3*v,j=3*id;
      const length=metric?Math.hypot(xyz[i]-xyz[j],xyz[i+1]-xyz[j+1],xyz[i+2]-xyz[j+2]):1;
      const d=best+length;
      if(d<=limit&&d<(distance.get(id)??Infinity)){
        distance.set(id,d);front.add(id);
      }
    }
  }
  return {hits,count:distance.size-1};
}

const renderCortical=(()=>{
  const root='fixtures/SUMA/';
  const measures={
    thickness:['Thickness',0,5,' mm'],
    sulc:['Sulcal depth',-10,10,''],
    curv:['Curvature',-.4,.4,'']
  };
  const palette=[[37,91,128],[100,178,180],[245,230,190],[237,144,83],[181,53,32]];
  const states=['smoothwm','inflated'],canvases=[$('wm'),$('infl')];
  const scalar={},viewers=[],coords=[];
  let rows,scene,drag,queued=false,yaw=0,pitch=0;
  function buffer(key,Type){
    const raw=atob(corticalBuffers[key]),bytes=new Uint8Array(raw.length);
    for(let i=0;i<raw.length;i++)bytes[i]=raw.charCodeAt(i);
    return new Type(bytes.buffer);
  }
  function init(){
    const faces=buffer('faces',Uint16Array);
    rows=buffer('rows',Uint16Array);
    for(const [key,[,lo,hi]] of Object.entries(measures)){
      const values=buffer(key,Float32Array),colors=new Uint8ClampedArray(rows.length*3);
      values.forEach((value,id)=>{
        const x=Math.min(4,Math.max(0,(value-lo)*4/(hi-lo))),i=Math.min(3,Math.floor(x));
        for(let k=0;k<3;k++)colors[id*3+k]=palette[i][k]+(x-i)*(palette[i+1][k]-palette[i][k]);
      });
      scalar[key]={values,colors};
    }
    states.forEach((name,index)=>{
      const points=buffer(name,Float32Array),local=new Float32Array(points.length);
      coords.push(points);
      // Lateral left view. Subtract the centroid so rotations share a pivot.
      const center=[0,0,0];
      points.forEach((v,i)=>center[i%3]+=v/rows.length);
      for(let i=0;i<points.length;i+=3){
        local[i]=center[1]-points[i+1];
        local[i+1]=points[i+2]-center[2];
        local[i+2]=center[0]-points[i];
      }
      viewers.push(corticalRenderer(canvases[index],local,faces));
    });
  }
  function draw(){
    if(queued)return;
    queued=true;
    requestAnimationFrame(()=>{
      queued=false;
      if(!scene||$('corticalLab').hidden)return;
      const {seed,colors,sets,caption}=scene;
      viewers.forEach((viewer,i)=>{
        if(i===1&&$('inflatedPanel').hidden)return;
        const hidden=viewer.render({yaw,pitch,drag,seed,colors,hits:sets?.[i].hits,
          mode:+$('corticalView').value,zoom:+$('corticalZoom').value});
        const label=$(i?'inflCaption':'wmCaption');
        const xyz=coords[i].slice(seed*3,seed*3+3);
        const line=states[i]+' · '+caption(i)+(hidden?' · hidden':'');
        label.replaceChildren(tag('b',line),tag('span','File XYZ ('+Array.from(xyz,x=>x.toFixed(1)).join(', ')+')'));
      });
    });
  }
  function pick(id){
    $('corticalSeed').value=id;
    renderLesson();
  }
  for(const canvas of canvases){
    canvas.onpointerdown=e=>{
      canvas.setPointerCapture(e.pointerId);
      drag={x:e.clientX,y:e.clientY,yaw,pitch};
    };
    canvas.onpointermove=e=>{
      if(!drag)return;
      const dx=e.clientX-drag.x,dy=e.clientY-drag.y;
      if(!drag.moved&&Math.hypot(dx,dy)<4)return;
      drag.moved=true;
      yaw=drag.yaw+dx*.009;pitch=drag.pitch+dy*.009;draw();
    };
    canvas.onpointercancel=()=>{drag=null;draw()};
    canvas.onpointerup=e=>{
      const click=drag&&!drag.moved;drag=null;
      if(!click){draw();return}
      const rect=canvas.getBoundingClientRect();
      const x=Math.floor((e.clientX-rect.left)*canvas.width/rect.width);
      const y=Math.floor((e.clientY-rect.top)*canvas.height/rect.height);
      const id=canvas.pickIDs?.[y*canvas.width+x];
      if(id>=0)pick(id);
    };
    canvas.onkeydown=e=>{
      if(!e.key.startsWith('Arrow'))return;
      e.preventDefault();
      yaw+=e.key==='ArrowLeft'?-.16:e.key==='ArrowRight'?.16:0;
      pitch+=e.key==='ArrowUp'?-.16:e.key==='ArrowDown'?.16:0;
      draw();
    };
  }
  $('corticalReset').onclick=()=>{yaw=pitch=0;$('corticalZoom').value='1';$('corticalView').value='0';renderLesson()};
  $('corticalSeed').onchange=()=>{
    if(!$('corticalSeed').value||!$('corticalSeed').validity.valid)$('corticalSeed').value=scene.seed;
    renderLesson();
  };
  $('corticalSeed').onkeydown=e=>{if(e.key==='Enter')e.target.blur()};
  for(const key of ['measure','corticalView','corticalLimit','searchState'])$(key).oninput=renderLesson;
  $('corticalZoom').oninput=draw;
  $('corticalMethod').oninput=()=>{
    $('corticalLimit').value=$('corticalMethod').value==='mm'?6:4;
    history.replaceState(null,'','#lesson-12-'+$('corticalMethod').value);
    renderLesson();
  };
  new ResizeObserver(draw).observe(canvases[0]);

  return function render(){
    if(!rows)init();
    const search=step===11,map=step===10,method=$('corticalMethod').value,metric=method==='mm';
    const seed=+$('corticalSeed').value,key=$('measure').value;
    const {values,colors}=scalar[key],[label,lo,hi,units]=measures[key];
    const file={path:'std.60.lh.'+key+'.niml.dset'},row=rows[seed];
    const value=values[seed].toFixed(4)+units,near=viewers[0].near;
    $('lessonTitle').textContent=search?'Search neighboring vertices.':map?'Map smoothwm to inflated.':'Read a cortical dataset.';
    $('lessonText').textContent=search?
      'Pick a seed on either surface. Rings count triangle edges. Switch to edge distance to see how inflation changes the neighborhood in millimeters. Zoom in to inspect individual vertices.':
      map?'Pick a vertex on either surface. The spec links inflated to smoothwm through LocalDomainParent. Both states read the same NIML row, even as the vertex moves in space.':
      'Open the left smoothwm GIfTI surface and a matching NIML dataset. Click the cortex to follow a vertex ID to its stored row and scalar value.';
    $('nodeInspector').hidden=step!==9;$('inflatedPanel').hidden=step===9;
    $('corticalFile').textContent=file.path;
    $('corticalReadout').textContent='Vertex '+seed+' → row '+row+' · '+label+' '+value;
    $('nodeHeading').textContent='Vertex '+seed+' → row '+row;
    $('nodeExplanation').textContent='Column 0 · '+label+' '+value;
    $('scaleMin').textContent=lo;$('scaleMax').textContent=hi+units;
    $('scaleKey').hidden=$('corticalView').value!=='0';
    $('neighborList').hidden=$('patchKey').hidden=!search;
    $('distanceComparison').hidden=!search||!metric;
    const mesh={root,name:'std.60.lh.smoothwm.gii'};
    let sets;
    if(search){
      $('corticalLimit').max=metric?20:10;
      const limit=+$('corticalLimit').value;
      $('distanceComparison').textContent=seed===31731&&limit===6?
        'At 6 mm, both programs find 35 smoothwm neighbors. On inflated, SUMA finds 35 and Rust finds 36. The Rust shortest-path search also reaches vertex 31884.':
        'Teal shows shortest paths along mesh edges, as in Rust. SUMA searches in layers and can reach a different set.';
      $('limitName').textContent=metric?'Radius':'Rings';
      $('limitValue').textContent=limit+(metric?' mm':'');
      const a=corticalNeighborhood(near,coords[0],seed,limit,metric);
      const b=metric?corticalNeighborhood(near,coords[1],seed,limit,true):a;
      sets=[a,b];
      const neighbors=[...near[seed]].sort((a,b)=>a-b);
      $('neighborButtons').replaceChildren(...neighbors.map(id=>{
        const btn=tag('button',String(id));
        btn.title=label+' '+values[id].toFixed(4)+units;
        btn.onclick=()=>pick(id);return btn;
      }));
      facts([['Seed',seed],['Smoothwm',a.count],['Inflated',b.count]]);
      $('detail').textContent='Neighbor counts exclude the seed. Both code samples include it in the output. Choose “Code for” to change the input geometry.';
      $('note').textContent=metric?'The viewer follows Rust’s shortest paths along mesh edges. SUMA_getoffsets2 propagates distances in layers, so its results can differ. Each state uses its own edge lengths.':
        'The indexed triangles are identical, so the same rings reach the same vertices. SUMA_NodeNeighborMask omits the seed. The C loop adds it to match within_rings().';
      mesh.name='std.60.lh.'+$('searchState').value+'.gii';
      searchCode(seed,method,limit,null,mesh);
    }else{
      facts([['Vertices',rows.length],['Faces',72000],['Rows',rows.length]]);
      $('detail').textContent=map?'std.60.teaching_lh.spec · std.smoothwm → std.inflated · Same indexed triangles':
        'std.60.lh.smoothwm.gii · '+file.path+' · Column 0';
      $('note').textContent=map?'Use vertex IDs only within the verified shared domain. No resampling is needed here. SUMA reverses X and Y on loading these GIfTI files. The C sample converts back to file XYZ for comparison.':
        'These three files are dense. Use the node-to-row lookup even when the IDs happen to equal the row numbers. Choose the 42-node mesh to try sparse NIML and GIfTI data.';
      if(map)mapCode(seed,file,0,root);else dataCode(seed,file,0,mesh);
    }
    scene={seed,colors,sets,caption:i=>search?sets[i].count+' neighbors':'ID '+seed+' · '+value};
    draw();
  };
})();
