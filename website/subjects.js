'use strict';
// Different subjects need independent native geometry, scalar data and maps.
const renderSubjects=(()=>{
  const root=$('subjectLab'),shape=$('subjectShape'),color=$('subjectColor');
  const idBox=$('subjectID'),highlight=$('subjectLandmark');
  const canvases=[$('subjectA'),$('subjectB')], N=36002;
  const stages=all('[data-stage]'),scores=all('[data-score]');
  const palette=[[43,64,162],[30,160,215],[33,179,134],[205,215,92],[241,126,48],[175,34,41]];
  const depthPalette=[[39,90,147],[104,180,198],[234,235,209],[224,140,75],[151,52,39]];
  const files={},pairs={},metrics={};
  let stage='sphere.reg',grid,active,views,version=0,queued=false;
  let yaw=0,pitch=0,drag,zoom=1,seed=15506;
  function loadScript(name){
    if(!files[name])files[name]=new Promise((resolve,reject)=>{
      const script=document.createElement('script');
      script.src='subjects-'+name+'.js?v=teaching2';
      script.onload=resolve;
      script.onerror=()=>{delete files[name];reject(new Error('Could not load '+script.src))};
      document.head.append(script);
    });
    return files[name];
  }
  // The offline snapshot is gzipped, with separate arrays per subject.
  async function unpack(encoded){
    let bytes;
    if(Uint8Array.fromBase64)bytes=Uint8Array.fromBase64(encoded);
    else{
      const raw=atob(encoded);
      bytes=new Uint8Array(raw.length);
      for(let i=0;i<raw.length;i++)bytes[i]=raw.charCodeAt(i);
    }
    const stream=new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
    const buffer=await new Response(stream).arrayBuffer();
    let offset=0;
    return (Type,length)=>{
      const end=offset+Type.BYTES_PER_ELEMENT*length;
      if(end>buffer.byteLength)throw new Error('Incomplete surface data');
      const result=new Type(buffer.slice(offset,end));
      offset=end;
      return result;
    };
  }
  async function readSide(encoded,side,native){
    const read=await unpack(encoded),n=native?subjectMaps.counts[side]:N;
    const s={n,wm:read(Int16Array,3*n),inflated:read(Int16Array,3*n),
      depth:read(Float32Array,n),central:read(Uint8Array,n)};
    if(native)s.faces=read(Uint32Array,6*n-12);
    else{
      s.faces=grid.faces;
      s.nodes=read(Uint32Array,3*n);
      s.weights=read(Float32Array,3*n);
    }
    return s;
  }
  function measure([a,b]){
    let x=0,y=0,xx=0,yy=0,xy=0,hits=0,total=0;
    for(let i=0;i<N;i++){
      const u=a.depth[i],v=b.depth[i];
      x+=u;y+=v;xx+=u*u;yy+=v*v;xy+=u*v;
      hits+=a.central[i]*b.central[i];
      total+=a.central[i]+b.central[i];
    }
    return {r:(N*xy-x*y)/Math.sqrt((N*xx-x*x)*(N*yy-y*y)),dice:2*hits/total};
  }
  function orientGrid(faces,xyz){
    // Use the same camera basis for both subjects and both sphere stages.
    // Put the teaching landmark near the center of the visible hemisphere.
    const pitch0=1.84,cs=Math.cos(pitch0),sn=Math.sin(pitch0);
    for(let j=0;j<xyz.length;j+=3){
      const [x,y,z]=xyz.subarray(j,j+3),k=100/Math.hypot(x,y,z);
      xyz.set([-y*k,(z*cs+x*sn)*k,(z*sn-x*cs)*k],j);
    }
    return {faces,xyz};
  }
  async function prepare(native){
    await loadScript('maps');
    if(!grid){
      const read=await unpack(subjectMaps.grid);
      const faces=read(Uint16Array,72000*3),xyz=read(Float32Array,3*N);
      grid=orientGrid(faces,xyz);
    }
    for(const key of ['sphere','sphere.reg']){
      if(!pairs[key]){
        pairs[key]=await Promise.all(subjectMaps[key].map((buf,i)=>readSide(buf,i,false)));
        metrics[key]=measure(pairs[key]);
      }
    }
    if(native&&!pairs.native){
      await loadScript('native');
      pairs.native=await Promise.all(subjectNative.map((buf,i)=>readSide(buf,i,true)));
    }
  }
  function positions(s,state=shape.value){
    if(state==='sphere')return grid.xyz;
    const buf=s[state],xyz=new Float32Array(buf.length);
    const lo=[Infinity,Infinity,Infinity],hi=lo.map(x=>-x);
    for(let j=0;j<buf.length;j+=3){
      xyz[j]=-buf[j+1]/100;xyz[j+1]=buf[j+2]/100;xyz[j+2]=-buf[j]/100;
      for(let k=0;k<3;k++){
        lo[k]=Math.min(lo[k],xyz[j+k]);hi[k]=Math.max(hi[k],xyz[j+k]);
      }
    }
    for(let i=0;i<xyz.length;i++)xyz[i]-=(lo[i%3]+hi[i%3])*.5;
    return xyz;
  }
  function recolor(){
    if(!active)return;
    const byID=color.value==='id',colors=byID?palette:depthPalette;
    const max=stage==='native'?Math.max(...subjectMaps.counts)-1:N-1;
    for(const s of active){
      s.colors=new Uint8ClampedArray(s.n*3);
      for(let i=0;i<s.n;i++){
        const t=byID?i/max:Math.max(0,Math.min(1,.5+s.depth[i]/20));
        const f=(colors.length-1)*t,j=Math.min(colors.length-2,Math.floor(f));
        for(let k=0;k<3;k++)s.colors[3*i+k]=colors[j][k]+(f-j)*(colors[j+1][k]-colors[j][k]);
      }
    }
    $('subjectLegend').hidden=color.value==='plain';
    $('subjectLow').textContent=byID?'ID 0':'−10';
    $('subjectHigh').textContent=byID?'ID '+max:'Depth +10';
    $('subjectLegend').querySelector('i').style.background='linear-gradient(to right,'+colors.map(c=>'rgb('+c.join(',')+')').join(',')+')';
    draw();
  }
  function rebuild(){
    if(!active)return;
    views=active.map((s,i)=>corticalRenderer(canvases[i],positions(s),s.faces,undefined,true));
    recolor();
  }
  function draw(){
    if(queued)return;
    queued=true;
    requestAnimationFrame(()=>{
      queued=false;
      if(root.hidden||!active||!views||step!==12)return;
      active.forEach((s,i)=>{
        const exists=seed<s.n;
        const hidden=views[i].render({yaw,pitch,drag,seed:exists?seed:undefined,
          zoom:exists?zoom:1,mode:color.value==='plain'?1:0,colors:s.colors,
          landmark:highlight.checked?s.central:null});
        $('subjectCaption'+'AB'[i]).textContent=exists?
          'ID '+seed+' · '+(s.central[seed]?'central sulcus':'outside strip')+(hidden?' · hidden':''):'No vertex '+seed;
      });
    });
  }
  function inspect(){
    if(!active)return;
    idBox.value=seed;
    const native=stage==='native';
    active.forEach((s,i)=>{
      const row=$('subjectRow'+'AB'[i]);
      if(seed>=s.n){row.textContent='This mesh ends at ID '+(s.n-1);return}
      const start=3*seed;
      const pos=Array.from(s.wm.subarray(start,start+3),v=>(v/100).toFixed(1));
      row.textContent='Sulc '+s.depth[seed].toFixed(2)+' · WM ('+pos.join(', ')+')';
      if(native)return;
      const cells=document.createElement('div');
      for(let k=start;k<start+3;k++){
        const cell=document.createElement('span'),node=document.createElement('b');
        cell.style.setProperty('--share',100*s.weights[k]+'%');
        node.textContent=s.nodes[k];cell.append(node,s.weights[k].toFixed(4));cells.append(cell);
      }
      row.append(cells);
    });
    const state=native?'sphere.reg':stage;
    const args='fixtures/SUMA "$N27" '+state+' '+(native?15506:seed);
    $('subjectRun').textContent=(native?'The code below demonstrates the registered output at standard ID 15506. ':
      'The boxes show each source triangle’s native IDs and weights. ')+
      'Set N27 to the unpacked suma_MNI_N27 directory, then run from afni-labs/website.';
    $('subjectCommand').textContent='cargo run --release --example map_subjects -- '+args;
    example('map_subjects',args);
    draw();
  }
  function describe(){
    const before=metrics.sphere,after=metrics['sphere.reg'];
    $('scoreBefore').textContent='r = '+before.r.toFixed(3);
    $('scoreAfter').textContent='r = '+after.r.toFixed(3);
    $('subjectReading').textContent='The yellow central sulcus masks overlap more after registration. Their Dice score rises from '+before.dice.toFixed(3)+' to '+after.dice.toFixed(3)+
      ' (1 means identical masks). Both comparisons use the same LD 60 grid. These numbers describe this pair and do not independently validate registration accuracy.';
    $('subjectStatus').textContent={
      native:'Equal numbers have no shared anatomical meaning here. Each brain still has its original vertex order.',
      sphere:'The grid is shared, but the folds have yet to be aligned. At ID 15506 only A lands in the central sulcus.',
      'sphere.reg':'Both registered maps place ID 15506 in the central sulcus. Try Sphere only to see where the same ID lands before registration.'
    }[stage];
    facts([['A input','151,390'],['B input','177,828'],['LD 60','36,002']]);
    $('detail').textContent='The same standard ID can point to different source triangles. Each set of weights reconstructs one subject’s own smoothwm coordinates.';
    $('note').textContent='MapIcosahedron uses an existing spherical registration. The plain sphere run is a control. C and Rust selected identical native triangles and parcel keys in both runs.';
    if($('rust').textContent!==subjectMaps.rs){code('rust',subjectMaps.rs);code('c',subjectMaps.c)}
  }
  async function render(){
    const token=++version,native=stage==='native';
    $('icoSingle').setAttribute('aria-current','false');
    $('icoPair').setAttribute('aria-current','false');
    $('lessonText').textContent='Two people, two left hemispheres. Follow the central sulcus from independent meshes to a common grid. Switch between a sphere and the folded cortex to see what registration changes.';
    stages.forEach(b=>b.setAttribute('aria-pressed',b.dataset.stage===stage));
    scores.forEach(b=>b.setAttribute('aria-pressed',b.dataset.score===stage));
    $('showSphere').disabled=native;
    if(native&&shape.value==='sphere')shape.value='inflated';
    $('subjectExample').disabled=native;
    $('subjectExample').hidden=native;
    $('subjectStatus').textContent='Loading the two surfaces…';
    active=null;
    try{
      await prepare(native);
      if(token!==version||root.hidden)return;
      active=pairs[stage];
      idBox.max=Math.max(...active.map(s=>s.n))-1;
      if(seed>+idBox.max)seed=15506;
      describe();rebuild();inspect();
    }catch(error){
      $('subjectStatus').textContent='Unable to load the comparison. '+error.message;
    }
  }
  for(const b of [...stages,...scores])b.onclick=()=>{stage=b.dataset.stage||b.dataset.score;render()};
  idBox.onchange=()=>{
    if(idBox.value!==''&&Number.isInteger(+idBox.value)&&+idBox.value>=0&&+idBox.value<=+idBox.max)seed=+idBox.value;
    inspect();
  };
  idBox.onkeydown=e=>{if(e.key==='Enter')idBox.blur()};
  shape.oninput=rebuild;color.oninput=recolor;highlight.oninput=draw;
  $('subjectZoom').onclick=()=>{zoom=zoom===1?4:1;$('subjectZoom').setAttribute('aria-pressed',zoom===4);draw()};
  function reset(){
    yaw=pitch=0;zoom=1;seed=15506;highlight.checked=true;
    $('subjectZoom').setAttribute('aria-pressed','false');
  }
  $('subjectExample').onclick=()=>{reset();stage='sphere.reg';render()};
  $('subjectReset').onclick=()=>{reset();stage='sphere.reg';shape.value='inflated';color.value='id';render()};
  for(const canvas of canvases){
    canvas.onpointerdown=e=>{
      canvas.setPointerCapture(e.pointerId);
      drag={x:e.clientX,y:e.clientY,yaw,pitch};
    };
    canvas.onpointermove=e=>{
      if(!drag)return;
      const x=e.clientX-drag.x,y=e.clientY-drag.y;
      if(!drag.moved&&Math.hypot(x,y)<4)return;
      drag.moved=true;yaw=drag.yaw+x*.009;pitch=drag.pitch+y*.009;draw();
    };
    canvas.onpointercancel=()=>{drag=null;draw()};
    canvas.onpointerup=e=>{
      const moved=drag?.moved;drag=null;
      if(moved){draw();return}
      if(!active)return;
      const rect=canvas.getBoundingClientRect();
      const x=Math.floor((e.clientX-rect.left)*canvas.width/rect.width);
      const y=Math.floor((e.clientY-rect.top)*canvas.height/rect.height);
      const id=canvas.pickIDs?.[y*canvas.width+x];
      if(id>=0){seed=id;inspect()}
    };
    canvas.onkeydown=e=>{
      if(!e.key.startsWith('Arrow'))return;
      e.preventDefault();
      yaw+=e.key==='ArrowLeft'?-.15:e.key==='ArrowRight'?.15:0;
      pitch+=e.key==='ArrowUp'?-.15:e.key==='ArrowDown'?.15:0;draw();
    };
  }
  new ResizeObserver(draw).observe(canvases[0]);
  // Display the actual Rust grid for each density. Recover the original
  // 32-bit values from signed differences before using any as vertex IDs.
  function undelta(read,length){
    const ids=read(Uint32Array,length);
    for(let i=1;i<length;i++)ids[i]+=ids[i-1];
    return ids;
  }
  async function roiLevel({ld,maps,geometry,differences}){
    const n=10*ld*ld+2,read=await unpack(maps);
    const tables=[n,pairs.native[1].n,n,pairs.native[0].n].map(size=>undelta(read,size));
    let sphere=grid;
    if(geometry){
      const points=await unpack(geometry),xyz=new Float32Array(n*3);
      for(let k=0;k<3;k++){
        const axis=points(Int32Array,n);
        let value=0;
        for(let i=0;i<n;i++)xyz[3*i+k]=(value+=axis[i])/1000;
      }
      sphere=orientGrid(undelta(points,60*ld*ld),xyz);
    }
    return {ld,tables,sphere,differences};
  }
  // The nearest-only lesson can render before the larger triangle
  // tables finish loading. Keep each LD's data in a separate local file.
  render.roiWeights=async level=>{
    const {ld,tables}=level;
    await loadScript('bary'+ld);
    const read=await unpack(roiData.weights[ld]);
    delete roiData.weights[ld];
    return tables.map(({length})=>({
      ids:undelta(read,3*length),weights:read(Float64Array,2*length),
      values:new Float32Array(length),mask:new Uint8Array(length)
    }));
  };
  render.functionalData=async()=>{
    await Promise.all([loadScript('functional'),loadScript('parcels')]);
    const read=await unpack(functionalData.arrays),n=10242,m=198812;
    const xyz=read(Float32Array,3*n);
    const columns=functionalData.columns.map(meta=>({...meta,values:read(Float32Array,n)}));
    const alternative=await unpack(parcelData.extrema);
    return {xyz,columns,atlas:parcelData,
      extrema:{ids:alternative(Uint16Array,3*m),weights:alternative(Float64Array,3*m)},
      faces:read(Uint16Array,6*n-12),ids:read(Uint16Array,3*m),weights:read(Float64Array,3*m)};
  };
  render.roiData=async()=>{
    await Promise.all([prepare(true),loadScript('roi')]);
    const levels=await Promise.all(roiData.levels.map(roiLevel));
    return {native:pairs.native,positions,levels};
  };
  return render;
})();
