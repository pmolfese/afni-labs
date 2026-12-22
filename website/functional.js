'use strict';
// Load this experiment only when the reader approaches the functional example.
function initFunctional(gridFaces){
  const observer=new IntersectionObserver(async entries=>{
    if(!entries.some(entry=>entry.isIntersecting))return;
    observer.disconnect();
    try{
      functionalInspector(gridFaces,await renderSubjects.functionalData());
    }catch(error){
      $('funcStatus').textContent='Could not load the LD 141 example. '+error.message;
    }
  },{rootMargin:'400px'});
  observer.observe($('funcLab'));
}

function functionalInspector(gridFaces,{xyz,columns,faces,ids,weights,atlas,extrema}){
  const n=xyz.length/3,m=ids.length/3,boundary=184107;
  let parcels=location.hash==='#lesson-13-parcels';
  const initial=()=>parcels?(atlas.changed[0]??boundary):184302;
  if(gridFaces.length!==6*m-12)throw new Error('Expected LD 141 topology.');
  const targetXYZ=new Float32Array(3*m);
  const best=new Int32Array(n).fill(-1);
  const winners=new Uint16Array(m),keys=new Uint32Array(m);
  const maps={suma:{ids,weights},extrema};
  let method,right;
  function setCenter(next){
    if(method===next)return;
    method=next;
    ({ids,weights}=maps[method]);
    best.fill(-1);
    // Reuse the same rows for geometry and all functional columns. Round XYZ
    // to f32 only after summing, as in MapRows::positions_to_std.
    for(let i=0;i<m;i++){
      let x=0,y=0,z=0,win=3*i;
      for(let j=3*i;j<3*i+3;j++){
        const id=ids[j],w=weights[j];
        x+=w*xyz[3*id];y+=w*xyz[3*id+1];z+=w*xyz[3*id+2];
        if(w>weights[win])win=j;
        if(best[id]<0||w>weights[best[id]])best[id]=j;
      }
      winners[i]=ids[win];
      keys[i]=atlas.keys[winners[i]];
      targetXYZ[3*i]=x;targetXYZ[3*i+1]=y;targetXYZ[3*i+2]=z;
    }
    // A new fit changes geometry, parcel winners and every column.
    right=view(target,targetXYZ,gridFaces);
    for(const {values,mapped} of columns){
      for(let i=0;i<m;i++){
        const j=3*i;
        mapped[i]=weights[j]*values[ids[j]]+weights[j+1]*values[ids[j+1]]+weights[j+2]*values[ids[j+2]];
      }
    }
    for(const button of document.querySelectorAll('[data-center]')){
      button.setAttribute('aria-pressed',String(button.dataset.center===method));
    }
    const vector=atlas.centers[method];
    $('fitVector').textContent=vector.map(x=>x.toFixed(9)).join('  ');
    $('fitOverride').textContent='--center '+vector.join(' ');
    const alternate=method==='extrema';
    $('parcelStats').textContent='Compared with C across '+m.toLocaleString('en-US')+' targets, '+
      (alternate?Object.keys(atlas.differences).length:0)+' winning vertices and '+
      (alternate?atlas.changed.length:0)+' labels differ.';
    updateDataset();
  }
  const picker=$('funcColumn');
  const cards=[];
  columns.forEach(({label,stat},index)=>{
    columns[index].mapped=new Float64Array(m);
    picker.add(new Option(index+' · '+label,index));
    // The fixture stores six adjacent effect and t pairs.
    if(!stat){
      const pair=document.createElement('div'),name=document.createElement('b');
      name.textContent=label;
      pair.append(name);$('funcColumns').append(pair);
    }
    const button=document.createElement('button'),value=document.createElement('span');
    button.append(stat?'t':'Effect',value);
    button.onclick=()=>showColumn(index);
    $('funcColumns').lastElementChild.append(button);
    cards.push({button,value});
  });
  const stops=[[44,44,109],[47,110,181],[31,177,173],[171,214,109],
    [254,215,85],[250,120,60],[180,36,58]];
  function view(canvas,points,triangles){
    const colors=new Uint8ClampedArray(points.length);
    for(let j=0;j<points.length;j+=3){
      const x=points[j];
      points[j]=-points[j+1];points[j+1]=points[j+2];points[j+2]=-x;
    }
    const renderer=corticalRenderer(canvas,points,triangles,null,true);
    return {
      render:opts=>renderer.render({...opts,colors,mode:parcels?4:0}),
      labels(keys){
        for(let i=0;i<keys.length;i++)colors.set(atlas.table[keys[i]].rgb,3*i);
      },
      color(values,low,high){
        for(let i=0;i<values.length;i++){
          const t=Math.max(0,Math.min(6,(values[i]-low)*6/(high-low)));
          const a=Math.min(5,Math.floor(t));
          for(let k=0;k<3;k++)colors[3*i+k]=stops[a][k]+(t-a)*(stops[a+1][k]-stops[a][k]);
        }
      }
    };
  }
  const source=$('funcSource'),target=$('funcTarget'),field=$('funcID'),wire=$('funcWire');
  // view() rotates the coordinates in place. Keep the GIfTI source intact.
  const displayXYZ=xyz.slice();
  const left=view(source,displayXYZ,faces);
  let active,sourcePick;
  function showColumn(index){
    active=columns[index];picker.selectedIndex=index;
    const {values,mapped,stat}=active;
    // Round the legend limits outwards to include every source value.
    const unit=stat?10:1000;
    const low=Math.floor(Math.min(...values)*unit)/unit;
    const high=Math.ceil(Math.max(...values)*unit)/unit;
    $('funcLow').textContent=low.toFixed(stat?1:3);
    $('funcHigh').textContent=high.toFixed(stat?1:3);
    $('funcKind').textContent=$('funcValueHead').textContent=stat?'t-statistic':'Effect';
    left.color(values,low,high);right.color(mapped,low,high);
    cards.forEach(({button},i)=>button.setAttribute('aria-pressed',String(i===index)));
    select(selected,sourcePick);
  }
  const colors=['#70389b','#006159','#a23651'];
  const corners=[[80,16],[18,107],[142,107]];
  let selected=initial(),triangle,yaw=0,pitch=0,zoom=1,drag,frame;
  function draw(){
    if(frame)return;
    frame=requestAnimationFrame(()=>{
      frame=null;
      if(!source.clientWidth)return;
      const opts={yaw,pitch,zoom,drag:!!drag?.moved,edges:wire.checked};
      const hiddenLeft=left.render({...opts,triangle});
      const hiddenRight=right.render({...opts,seed:selected});
      $('funcVisibility').textContent=hiddenLeft||hiddenRight?'Dashed markers are behind a fold. Rotate to reveal them.':'';
    });
  }
  function select(id,from){
    selected=id;field.value=id;sourcePick=from;
    const {mapped,values,label}=active;
    const winner=winners[id];
    $('funcRowID').textContent=id;
    cards.forEach(({button,value},i)=>{
      const col=columns[i];
      value.textContent=col.mapped[id].toFixed(col.stat?4:6);
      button.setAttribute('aria-label',col.label+' '+value.textContent);
    });
    triangle={ids:ids.subarray(3*id,3*id+3),weights:weights.subarray(3*id,3*id+3),colors};
    let sum=0,x=0,y=0;
    const rows=triangle.ids;
    $('funcTerms').replaceChildren();
    rows.forEach((node,i)=>{
      const w=triangle.weights[i],v=values[node];
      sum+=w;x+=w*corners[i][0];y+=w*corners[i][1];
      const row=$('funcTerms').insertRow();
      const key=row.insertCell(),badge=document.createElement('b');
      badge.textContent='ABC'[i];badge.style.background=colors[i];key.append(badge,' '+node);
      if(parcels){
        const key=atlas.keys[node];
        const parcel=row.insertCell();
        parcel.append(swatch(key),atlas.table[key].name);
        row.insertCell().textContent=w.toFixed(8);
        row.insertCell().textContent=key;
        if(node===winner){
          row.classList.add('picked');
          row.cells[0].append(' ✓');
        }
        return;
      }
      if(node===from)row.classList.add('picked');
      row.insertCell().textContent=v.toFixed(8);
      row.insertCell().textContent=w.toFixed(6);
      row.insertCell().textContent=(w*v).toFixed(9);
    });
    $('funcPoint').setAttribute('cx',x);$('funcPoint').setAttribute('cy',y);
    $('funcRays').setAttribute('d',corners.map(([a,b])=>'M'+a+' '+b+'L'+x+' '+y).join(''));
    $('funcSum').textContent=sum.toFixed(6);
    $('funcResult').textContent=mapped[id].toFixed(9);
    if(parcels)compareWinners(id);
    else {
      $('funcEffect').textContent=label+' = '+mapped[id].toFixed(9);
      const other=method==='suma'?'extrema':'suma';
      const row=maps[other],j=3*id;
      const alt=[j,j+1,j+2].reduce((sum,k)=>sum+row.weights[k]*values[row.ids[k]],0);
      $('funcAlternate').textContent=(other==='suma'?'SUMA fit':'Opposing extrema')+' · '+alt.toFixed(9);
    }
    draw();
  }
  function swatch(key){
    const chip=document.createElement('i');
    chip.className='parcelSwatch';
    chip.style.backgroundColor='rgb('+atlas.table[key].rgb.join(',')+')';
    return chip;
  }
  function compareWinners(id){
    const result=$('funcEffect'),key=keys[id],diff=atlas.differences[id];
    const rust=winners[id],c=diff?.winner??rust;
    const offset=3*id;
    $('parcelStep').textContent=atlas.changed.includes(id)?
      'Case '+(1+atlas.changed.indexOf(id))+' of '+atlas.changed.length:'';
    const summary=document.createElement('small');
    summary.textContent='Vertex '+rust+' → key '+key;
    result.replaceChildren(swatch(key),atlas.table[key].name,summary);
    $('parcelMatch').textContent='Selected fit vs C · '+(c===rust?'Same vertex and label':
      atlas.keys[c]===key?'Different vertices, same label':'Different labels');
    $('parcelCompare').replaceChildren();
    const comparisons=[['C · SUMA',c,diff?.weights]];
    for(const [fit,title] of [['suma','Rust · SUMA fit'],['extrema','Rust · Opposing extrema']]){
      const {ids,weights}=maps[fit];
      const w=weights.subarray(offset,offset+3);
      comparisons.push([title,ids[offset+w.indexOf(Math.max(...w))],w,fit]);
    }
    for(const [title,node,weights,fit] of comparisons){
      const line=document.createElement('div'),name=document.createElement('b');
      const k=atlas.keys[node];
      line.classList.toggle('activeFit',fit===method);
      name.textContent=title+(fit===method?' ✓':'');
      line.append(name,swatch(k),atlas.table[k].name+' · key '+k+' · vertex '+node);
      // Only rows with different winners have C weights in the snapshot.
      if(diff){
        const w=document.createElement('span');
        w.textContent=Array.from(weights,(v,i)=>'ABC'[i]+' '+v.toFixed(8)).join('   ');
        line.append(w);
      }
      $('parcelCompare').append(line);
    }
  }
  function updateDataset(){
    parcels=location.hash==='#lesson-13-parcels';
    $('funcLab').classList.toggle('parcels',parcels);
    $('funcParcels').setAttribute('aria-current',String(parcels));
    $('funcContinuous').setAttribute('aria-current',String(!parcels));
    for(const el of document.querySelectorAll('#func141 .weightedOnly'))el.hidden=parcels;
    for(const el of document.querySelectorAll('#func141 .parcelOnly'))el.hidden=!parcels;
    $('funcTable').setAttribute('aria-label',parcels?'Nearest neighbor parcel selection':'Barycentric interpolation of the selected column');
    $('funcWeightHead').textContent=parcels?'Weight':'× Weight';
    $('funcLastHead').textContent=parcels?'Key':'Contribution';
    if(!parcels){showColumn(picker.selectedIndex);return}
    $('funcValueHead').textContent='Starter parcel';
    left.labels(atlas.keys);right.labels(keys);
    select(selected,sourcePick);
  }
  for(const button of document.querySelectorAll('[data-center]')){
    button.onclick=()=>setCenter(button.dataset.center);
  }
  $('parcelNext').hidden=!atlas.changed.length;
  // Center in the renderer's coordinate frame for orienting the camera.
  const center=[0,0,0];
  for(let i=0;i<n;i++)for(let k=0;k<3;k++)center[k]+=displayXYZ[3*i+k]/n;
  function faceTarget(id){
    // Face the selected side of the hemisphere before highlighting the row.
    const [x,y,z]=center.map((v,k)=>targetXYZ[3*id+k]-v);
    yaw=Math.atan2(-x,z);pitch=Math.atan2(y,Math.hypot(x,z));
    select(id);
  }
  $('parcelNext').onclick=()=>faceTarget(atlas.changed[(atlas.changed.indexOf(selected)+1)%atlas.changed.length]);
  window.addEventListener('hashchange',()=>{
    if(isDatasetLesson()&&parcels!==(location.hash==='#lesson-13-parcels'))updateDataset();
  });
  function pick(canvas,e){
    const box=canvas.getBoundingClientRect();
    const x=Math.floor((e.clientX-box.left)*canvas.width/box.width);
    const y=Math.floor((e.clientY-box.top)*canvas.height/box.height);
    if(x<0||y<0||x>=canvas.width||y>=canvas.height)return;
    const id=canvas.pickIDs?.[y*canvas.width+x];
    if(!(id>=0))return;
    if(canvas===target)select(id);
    else if(best[id]>=0)select(Math.floor(best[id]/3),id);
  }
  for(const canvas of [source,target]){
    canvas.onpointerdown=e=>{
      if(drag||e.button!==0)return;
      canvas.setPointerCapture(e.pointerId);
      drag={pointer:e.pointerId,x:e.clientX,y:e.clientY,yaw,pitch};
    };
    canvas.onpointermove=e=>{
      if(drag?.pointer!==e.pointerId)return;
      const dx=e.clientX-drag.x,dy=e.clientY-drag.y;
      if(!drag.moved&&Math.hypot(dx,dy)<4)return;
      drag.moved=true;
      yaw=drag.yaw+dx*.009;pitch=drag.pitch+dy*.009;draw();
    };
    canvas.onpointerup=e=>{
      if(drag?.pointer!==e.pointerId)return;
      if(!drag.moved)pick(canvas,e);
      drag=null;draw();
    };
    canvas.onlostpointercapture=()=>{if(drag){drag=null;draw()}};
    canvas.onkeydown=e=>{
      if(!e.key.startsWith('Arrow'))return;
      e.preventDefault();
      yaw+=e.key==='ArrowLeft'?-.13:e.key==='ArrowRight'?.13:0;
      pitch+=e.key==='ArrowUp'?-.13:e.key==='ArrowDown'?.13:0;
      draw();
    };
  }
  field.onchange=()=>select(field.value!==''&&field.validity.valid?field.valueAsNumber:selected);
  wire.onchange=draw;
  function setZoom(value){
    zoom=value;
    $('funcZoom').setAttribute('aria-pressed',String(zoom>1));
    draw();
  }
  $('funcZoom').onclick=()=>setZoom(zoom===1?8:1);
  $('funcReset').onclick=()=>{yaw=pitch=0;wire.checked=false;setZoom(1);if(parcels)faceTarget(initial());else select(initial())};
  $('parcelBoundary').onclick=()=>{yaw=pitch=0;wire.checked=true;setZoom(8);select(boundary)};
  $('funcStatus').textContent='Click LD 141 to inspect a triangle. Click a starter vertex to find where it carries the most weight. Drag either mesh to rotate both.';
  picker.onchange=()=>showColumn(picker.selectedIndex);
  picker.disabled=false;
  active=columns[0];picker.selectedIndex=0;
  setCenter('suma');
  if(parcels)faceTarget(selected);
  new ResizeObserver(draw).observe(source);
}
