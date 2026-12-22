'use strict';
// Each direction samples the source through the same grid at a given LD.
const renderRoi=(()=>{
  const root=$('roiLab'),radius=$('roiRadius'),node=$('roiNode');
  const shapeA=$('roiShapeA'),shapeB=$('roiShapeB');
  const method=$('roiMethod'),threshold=$('roiThreshold');
  let weightedReady=false,rescore=false;
  const cutoff=()=> (+threshold.value/100).toFixed(2);
  const depth=$('roiLD'),names=['A','Std','B'];
  const cards=Array.from(depth.options,option=>{
    const card=$('roiCard').content.firstElementChild.cloneNode(true);
    const ld=option.value,choose=card.querySelector('.roiChoose');
    card.dataset.ld=ld;
    choose.textContent='LD '+ld;
    choose.disabled=true;
    choose.onclick=()=>{depth.value=ld;changeDepth()};
    const nearest=card.querySelector('.roiResult'),weighted=nearest.cloneNode(true);
    nearest.classList.add('nearest');
    weighted.classList.add('weighted');
    weighted.querySelector('h4').textContent='Barycentric';
    weighted.hidden=true;
    card.append(weighted);
    for(const result of [nearest,weighted]){
      result.querySelector('canvas').setAttribute('aria-label',
        result.querySelector('h4').textContent+' LD '+ld+' on inflated A. Drag or use arrow keys to rotate.');
    }
    $('roiCards').append(card);
    return card;
  });
  const returns=cards.flatMap(card=>[...card.querySelectorAll('canvas')]);
  const canvases=[...names.map(key=>$('roi'+key)),returns[0]];
  const downloads=all('#roiLab [data-file]'),tools=all('#roiTools [data-tool]');
  const overlay=$('roiOverlay'),zoom=$('roiZoom'),fmt=n=>n.toLocaleString('en-US');
  let data,active,masks,brush,views,backgrounds,gesture,tool='draw',probe=98227;
  let focus=77240,closeup=true;
  let yaw=0,pitch=0,queued=false,rotate=false,dirty=true;
  const history=[];

  // Compressed adjacency for A. Visit each node once per dab even though
  // interior edges occur twice in the triangle list.
  function ringBrush({n,faces}){
    const start=new Uint32Array(n+1);
    for(const v of faces)start[v+1]+=2;
    for(let i=0;i<n;i++)start[i+1]+=start[i];
    const cursor=start.slice(),neighbors=new Uint32Array(start[n]);
    for(let i=0;i<faces.length;i+=3){
      for(let k=0;k<3;k++){
        const a=faces[i+k],b=faces[i+(k+1)%3];
        neighbors[cursor[a]++]=b;neighbors[cursor[b]++]=a;
      }
    }
    const seen=new Uint8Array(n),queue=new Uint32Array(n);
    return (seed,rings,value)=>{
      let head=0,tail=1;
      seen[seed]=1;queue[0]=seed;
      for(let r=0;r<rings;r++){
        const end=tail;
        while(head<end){
          const u=queue[head++];
          for(let j=start[u];j<start[u+1];j++){
            const v=neighbors[j];
            if(!seen[v]){seen[v]=1;queue[tail++]=v}
          }
        }
      }
      for(let j=0;j<tail;j++){masks[0][queue[j]]=value;seen[queue[j]]=0}
    };
  }
  function trace(){
    const state=masks[2][probe]?' · inside ROI':' · outside ROI';
    if(method.value==='bary'){
      const {ids,weights,values}=active.fields[1],u=weights[2*probe],v=weights[2*probe+1];
      const terms=[u,v,Math.max(0,1-u-v)].map((w,k)=>ids[3*probe+k]+' ('+w.toFixed(3)+')');
      $('roiTrace').textContent='B '+probe+' = '+values[probe].toFixed(4)+state+
        ' · LD '+active.ld+' vertices and weights '+terms.join(', ');
    }else{
      const [toStd,fromStd]=active.tables,s=fromStd[probe];
      $('roiTrace').textContent='B '+probe+' ← LD '+active.ld+' vertex '+s+' ← A '+toStd[s]+state;
    }
  }
  function showTransfer(){
    const bary=method.value==='bary';
    masks=bary?active.weightedMasks:active.masks;
    const suffix=bary?'-bary-'+cutoff():'';
    setFile(downloads[1],'roi-std'+active.ld+suffix+'.1D');
    setFile(downloads[2],'roi-B-ld'+active.ld+suffix+'.1D');
    updateCommand();
    rescore=true;
    draw();
  }
  method.onchange=showTransfer;
  threshold.oninput=()=>{
    $('roiCutoffValue').textContent='≥ '+cutoff();
    threshold.setAttribute('aria-valuetext',cutoff());
    showTransfer();
  };
  $('roiHalf').onclick=()=>{threshold.value=50;threshold.oninput()};
  function changeDepth(){
    active=data.levels.find(level=>level.ld===+depth.value);
    const {ld,sphere}=active;
    views[1]=corticalRenderer(canvases[1],sphere.xyz,sphere.faces,undefined,true);
    cards.forEach(card=>{
      const selected=+card.dataset.ld===ld;
      card.classList.toggle('selected',selected);
      card.querySelector('.roiChoose').setAttribute('aria-pressed',selected);
    });
    showTransfer();
    draw(true);
  }
  depth.onchange=changeDepth;

  // Only the drawing is shared. For every LD, independently sample
  // A → standard → native B → standard → native A.
  function interpolate(level){
    let source=masks[0];
    for(const {ids,weights,values} of level.fields){
      for(let i=0;i<values.length;i++){
        const u=weights[2*i],v=weights[2*i+1],w=Math.max(0,1-u-v);
        values[i]=u*source[ids[3*i]]+v*source[ids[3*i+1]]+w*source[ids[3*i+2]];
      }
      // Intermediate masks are for display only. Carry the float field on.
      source=values;
    }
  }
  function compare(level,original,warnings,bary){
    const {ld,tables,card,differences}=level;
    const result=card.querySelector(bary?'.weighted':'.nearest');
    const stages=bary?level.fields.map(field=>field.mask):level.stages;
    const counts=[],t=+cutoff();
    let source=masks[0];
    if(bary&&dirty)interpolate(level);
    for(let k=0;k<tables.length;k++){
      const table=tables[k],target=stages[k];
      let count=0;
      if(bary){
        const values=level.fields[k].values;
        for(let j=0;j<table.length;j++){
          target[j]=values[j]>=t;
          count+=target[j];
        }
      }else{
        for(let j=0;j<table.length;j++){
          target[j]=source[table[j]];
          count+=target[j];
        }
      }
      counts.push(count);
      source=target;
    }
    const [onStd,onB,backCount,back]=counts;
    const returned=stages[3];
    let kept=0;
    for(let i=0;i<returned.length;i++)kept+=masks[0][i]&returned[i];
    const recovery=original?(100*kept/original).toFixed(1)+'%':'—';
    const dice=original?(2*kept/(original+back)).toFixed(3):'—';
    result.querySelector('.roiRecovery').textContent=recovery;
    result.querySelector('.roiDice').textContent=dice;
    result.querySelectorAll('.roiKey b').forEach((el,i)=>{
      el.textContent=fmt([kept,original-kept,back-kept][i]);
    });
    result.querySelector('.roiPath').textContent='B ('+fmt(onB)+') → LD '+ld+' ('+fmt(backCount)+') → A ('+fmt(back)+')';
    result.querySelector('.roiDownload').disabled=!back;
    if(bary)setFile(result.querySelector('.roiDownload'),'roi-A-ld'+ld+'-bary-'+cutoff()+'.1D');
    if(!bary&&differences){
      const labels=['outbound grid','native B','return grid','returned A'];
      const changes=[];
      differences.forEach((entries,i)=>{
        for(const [id,r,c] of entries){
          if(masks[0][r]!==masks[0][c])changes.push(labels[i]+' vertex '+id);
        }
      });
      if(changes.length)warnings.push('Nearest neighbor at LD '+ld+' differs from local SUMA at '+changes.join(', ')+'. Scores and downloads use Rust.');
    }
    if(level===active&&bary===(method.value==='bary')){
      const outward=[original,onStd,onB];
      names.forEach((key,i)=>{
        $('roiCount'+key).innerHTML='<b>'+fmt(outward[i])+'</b> / '+fmt(masks[i].length);
        downloads[i].disabled=!outward[i];
      });
      facts(names.map((key,i)=>[['Native A','LD '+ld,'Native B'][i],fmt(outward[i])]));
      if(bary&&original&&(!onStd||!onB))warnings.push('At this threshold the selected transfer has an empty intermediate mask. Fractional values still propagate.');
      else if(original&&!onStd)warnings.push('No LD '+ld+' vertex sampled this mark. Try a different grid or a wider brush.');
      else if(onStd&&!onB)warnings.push('No Colin27 vertex sampled these LD '+ld+' marks.');
    }
  }
  function transfer(){
    let original=0;
    for(let i=0;i<masks[0].length;i++)original+=masks[0][i];
    const warnings=[];
    for(const level of data.levels){
      compare(level,original,warnings,false);
      if(weightedReady)compare(level,original,warnings,true);
    }
    $('roiComparison').textContent=original?
      'All three grids start from '+(original===1?'one vertex':fmt(original)+' vertices')+' on Subject A. Select an LD to inspect its transfer above.':
      'Draw on A to compare recovery across the three standard meshes.';
    $('roiUndo').disabled=!history.length;
    $('roiClear').disabled=!original;
    if(!active.differences)warnings.push('This snapshot has no local C comparison.');
    $('roiWarning').textContent=warnings.join(' ');
    $('roiWarning').hidden=!warnings.length;
    trace();
  }
  async function loadWeights(){
    try{
      for(const level of data.levels){
        level.fields=await renderSubjects.roiWeights(level);
        level.weightedMasks=[level.masks[0],level.fields[0].mask,level.fields[1].mask];
        const download=level.card.querySelector('.weighted .roiDownload');
        download.onclick=()=>saveNodes(download,level.fields[3].mask);
      }
      weightedReady=true;
      for(const card of cards)card.querySelector('.weighted').hidden=false;
      threshold.disabled=$('roiHalf').disabled=method.options[1].disabled=false;
      $('roiWeightStatus').textContent='Include values at or above the threshold. Only the barycentric results change.';
      draw(false,true);
    }catch(error){
      $('roiWeightStatus').textContent='Unable to load barycentric data. '+error.message;
    }
  }
  function initViews(){
    const {native:[a,b],positions,levels}=data;
    const drawing=new Uint8Array(a.n);
    for(const card of cards){
      const level=levels.find(entry=>entry.ld===+card.dataset.ld);
      if(!level)throw new Error('Missing grid for LD '+card.dataset.ld);
      const {ld,tables}=level;
      level.card=card;
      level.stages=tables.map(table=>new Uint8Array(table.length));
      level.masks=[drawing,level.stages[0],level.stages[1]];
      card.querySelector('.roiTotal').textContent=fmt(tables[0].length)+' vertices';
      card.querySelector('.roiChoose').disabled=false;
      const download=card.querySelector('.roiDownload');
      setFile(download,'roi-returned-A-ld'+ld+'.1D');
      download.onclick=()=>saveNodes(download,level.stages[3]);
    }
    views=[null,null,null,corticalRenderer(canvases[3],positions(a,'inflated'),a.faces,undefined,true)];
    depth.disabled=false;
    changeDepth();
    // Within one subject, both display surfaces use the same native IDs.
    // Only the geometry and picking buffer change when a shape is selected.
    for(const [i,surface,shape] of [[0,a,shapeA],[2,b,shapeB]]){
      const update=()=>{
        views[i]=corticalRenderer(canvases[i],positions(surface,shape.value),surface.faces,undefined,true);
        draw(true);
      };
      shape.onchange=update;
      shape.disabled=false;
      update();
    }
  }
  // Cache the shaded cortex and frontmost IDs between camera changes.
  function draw(camera=false,changed=false){
    rotate ||= camera;dirty ||= changed;
    if(queued)return;
    queued=true;
    requestAnimationFrame(()=>{
      queued=false;
      if(root.hidden||!views||!canvases[0].clientWidth)return;
      if(dirty||rescore){transfer();dirty=rescore=false}
      if(rotate||!backgrounds){
        backgrounds=canvases.map((canvas,i)=>{
          views[i].render({yaw,pitch,drag:gesture?.turn,mode:i===1?3:1,
            focus,zoom:i===3&&closeup?5:1});
          const ctx=canvas.getContext('2d'),{width,height}=canvas;
          return {ids:canvas.pickIDs,base:ctx.getImageData(0,0,width,height),out:ctx.createImageData(width,height)};
        });
        rotate=false;
      }
      for(let i=0;i<3;i++)tint(backgrounds[i],canvases[i],masks[i],false);
      // One camera and one set of visible A IDs for all six panels.
      for(const level of data.levels){
        const original=overlay.value==='before',diff=overlay.value==='diff';
        tint(backgrounds[3],level.card.querySelector('.nearest canvas'),
          original?masks[0]:level.stages[3],diff);
        if(weightedReady)tint(backgrounds[3],level.card.querySelector('.weighted canvas'),
          original?masks[0]:level.fields[3].mask,diff);
      }
    });
  }
  function tint({base,out,ids},canvas,mask,compare){
    if(canvas.width!==base.width)canvas.width=base.width;
    if(canvas.height!==base.height)canvas.height=base.height;
    const pixels=out.data;
    pixels.set(base.data);
    for(let p=0;p<ids.length;p++){
      const id=ids[p];
      if(id<0)continue;
      const k=p*4,light=pixels[k+1];
      if(compare){
        const before=masks[0][id],after=mask[id];
        if(!before&&!after)continue;
        const color=before&&after?keptColor:before?missedColor:addedColor;
        const shade=.77+light*.0013;
        for(let c=0;c<3;c++)pixels[k+c]=color[c]*shade;
      }else if(mask[id]){
        pixels[k]=205+.28*light;pixels[k+1]=25+.31*light;pixels[k+2]=5+.04*light;
      }
    }
    canvas.getContext('2d').putImageData(out,0,0);
  }
  const keptColor=[0,166,151],missedColor=[240,37,122],addedColor=[255,193,15];
  function save(){
    if(history.length===30)history.shift();
    history.push({mask:masks[0].slice(),focus});
  }
  function reset(){yaw=pitch=0;draw(true)}
  function sample(){
    masks[0].fill(0);brush(77240,14,1);probe=98227;focus=77240;node.value=focus;
    radius.value=14;radius.oninput();select('draw');reset();draw(false,true);
  }
  function select(value){
    tool=value;
    tools.forEach(b=>b.setAttribute('aria-pressed',b.dataset.tool===tool));
    canvases[0].classList.toggle('paint',tool!=='rotate');
    $('roiApply').disabled=tool==='rotate';
    $('roiApply').textContent=tool==='erase'?'Erase here':'Apply brush';
  }
  for(const button of tools)button.onclick=()=>select(button.dataset.tool);
  radius.oninput=()=>$('roiSize').textContent=radius.value+(radius.value==='1'?' ring':' rings');
  $('roiReset').onclick=reset;
  overlay.onchange=()=>draw();
  zoom.onclick=()=>{
    closeup=!closeup;zoom.setAttribute('aria-pressed',String(closeup));draw(true);
  };
  $('roiSample').onclick=()=>{save();sample()};
  $('roiClear').onclick=()=>{save();masks[0].fill(0);draw(false,true)};
  $('roiUndo').onclick=()=>{
    if(!history.length)return;
    const prior=history.pop();
    masks[0].set(prior.mask);focus=prior.focus;node.value=focus;draw(true,true);
  };
  $('roiNodeForm').onsubmit=e=>{
    e.preventDefault();
    if(!brush||tool==='rotate')return;
    save();focus=+node.value;brush(focus,+radius.value,tool==='draw');draw(true,true);
  };
  function setFile(button,file){
    button.dataset.file=file;
    button.textContent='↓ '+file;
  }
  downloads.forEach((button,i)=>button.onclick=()=>saveNodes(button,masks[i]));
  function saveNodes(button,mask){
    const ids=[];
    mask.forEach((v,j)=>{if(v)ids.push(j)});
    const link=document.createElement('a');
    link.href=URL.createObjectURL(new Blob([ids.join('\n')+'\n'],{type:'text/plain'}));
    link.download=button.dataset.file;link.click();
    setTimeout(()=>URL.revokeObjectURL(link.href),10000);
  }
  function pick(canvas,x,y){
    const rect=canvas.getBoundingClientRect();
    const u=Math.floor((x-rect.left)*canvas.width/rect.width);
    const v=Math.floor((y-rect.top)*canvas.height/rect.height);
    if(u<0||u>=canvas.width||v<0||v>=canvas.height)return -1;
    return canvas.pickIDs[v*canvas.width+u];
  }
  function dab(x,y){
    const seed=pick(canvases[0],x,y);
    if(seed<0||seed===gesture.last)return;
    if(gesture.last===undefined)save();
    gesture.last=seed;node.value=seed;
    brush(seed,+radius.value,tool==='draw');draw(false,true);
  }
  [...canvases,...returns.slice(1)].forEach((canvas,i)=>{
    canvas.onpointerdown=e=>{
      if(gesture||e.button!==0||!backgrounds)return;
      canvas.setPointerCapture(e.pointerId);
      gesture={id:e.pointerId,x:e.clientX,y:e.clientY,turn:i!==0||tool==='rotate',travel:0};
      if(!gesture.turn)dab(e.clientX,e.clientY);
    };
    canvas.onpointermove=e=>{
      if(gesture?.id!==e.pointerId)return;
      const dx=e.clientX-gesture.x,dy=e.clientY-gesture.y,d=Math.hypot(dx,dy);
      gesture.travel+=d;
      if(gesture.turn){
        yaw+=dx*.012;pitch+=dy*.012;draw(true);
      }else{
        const steps=Math.ceil(d/Math.max(1,+radius.value/3));
        for(let j=1;j<=steps;j++)dab(gesture.x+dx*j/steps,gesture.y+dy*j/steps);
      }
      gesture.x=e.clientX;gesture.y=e.clientY;
    };
    canvas.onpointerup=canvas.onlostpointercapture=e=>{
      if(gesture?.id!==e.pointerId)return;
      if(i===2&&gesture.travel<4&&e.type==='pointerup'){
        const id=pick(canvas,e.clientX,e.clientY);
        if(id>=0){probe=id;trace()}
      }
      if(gesture.last!==undefined)focus=gesture.last;
      const move=gesture.turn||(closeup&&gesture.last!==undefined);
      gesture=null;draw(move);
    };
    canvas.onkeydown=e=>{
      if(!e.key.startsWith('Arrow'))return;
      e.preventDefault();
      yaw+=e.key==='ArrowLeft'?-.15:e.key==='ArrowRight'?.15:0;
      pitch+=e.key==='ArrowUp'?-.15:e.key==='ArrowDown'?.15:0;draw(true);
    };
  });
  const resize=new ResizeObserver(()=>draw(true));
  resize.observe(canvases[0]);resize.observe(canvases[3]);
  function updateCommand(){
    const spheres='fixtures/SUMA/lh.sphere.reg.gii "$N27/lh.sphere.reg.gii"';
    const flags=' --barycentric --threshold '+cutoff();
    const chosen=method.value==='bary'?flags:'';
    example('map_roi',spheres+' --ld '+active.ld+chosen+' --round-trip < roi-A.1D > returned-A-ld'+active.ld+'.1D');
    const args=spheres+' --ld "$ld"';
    $('roiCommand').textContent=[
      'for ld in 60 120 141; do',
      ...['nearest','bary'].flatMap(mode=>{
        const opts=args+(mode==='bary'?flags:'')+' --round-trip < roi-A.1D';
        return ['  ./map_roi-c '+opts+' > "c-'+mode+'-$ld.1D"',
          '  cargo run --release --example map_roi -- '+opts+' > "rust-'+mode+'-$ld.1D"',
          '  diff -u "c-'+mode+'-$ld.1D" "rust-'+mode+'-$ld.1D"'];
      }),
      'done'
    ].join('\n');
  }
  function functionalCode(){
    const full=$('funcFull').checked;
    const {c,rs}=roiData.functional;
    function steps(src,end){
      const imports=src.slice(0,src.indexOf('\n\n'));
      const body=src.slice(src.indexOf('    // 1.'),src.indexOf(end));
      return imports+'\n\n'+body.replace(/^    /gm,'').trimEnd();
    }
    // Keep the short listings focused on the selected fit. The complete
    // programs also parse overrides and print the center for verification.
    const extrema=document.querySelector('[data-center="extrema"]').getAttribute('aria-pressed')==='true';
    const functions=extrema?'extrema_sphere_center, map_surface_with_center':'map_surface';
    const mapping=extrema?
      'let center = extrema_sphere_center(&sphere)?;\nlet rows = map_surface_with_center(&grid, &sphere, center)?;':
      'let rows = map_surface(&grid, &sphere)?;';
    const shortRust=steps(rs,'    // Report the target');
    const shortC=steps(c,'    for (int id');
    code('funcC',full?c:shortC.slice(0,shortC.indexOf('// SUMA stores'))+
      shortC.slice(shortC.indexOf('SUMA_SurfaceObject *grid')));
    code('funcRs',full?rs:[
      'use afni_core::icosahedron::{linear_icosahedron, '+functions+', MapRows};',
      'use afni_io::adapt::surface_to_core;',
      'use afni_io::dset::DatasetReader;',
      'use afni_io::surface::Surface;',
      '',
      '// 1. Build LD 141 and place its vertices on the starter cortex.',
      'let grid = linear_icosahedron(141)?;',
      'let sphere = surface_to_core(&sphere)?;',
      mapping,
      shortRust.slice(shortRust.indexOf('let xyz = rows.'))
    ].join('\n'));
    $('funcHint').hidden=full;
  }
  $('funcFull').onchange=functionalCode;
  $('funcLab').addEventListener('click',event=>{
    if(event.target.matches('[data-center]')&&data)functionalCode();
  });
  $('jump141').onclick=()=>{location.hash='lesson-13-functional';$('func141').scrollIntoView()};
  return async function render(){
    $('icoSingle').setAttribute('aria-current','false');
    $('icoPair').setAttribute('aria-current','false');
    $('lessonTitle').textContent='Transfer an ROI between subjects.';
    $('lessonText').textContent='Draw on Subject A and map the ROI to Colin27 and back. Compare nearest neighbor and barycentric interpolation at LD 60, 120 and 141.';
    try{
      if(!data)data=await renderSubjects.roiData();
      if(root.hidden)return;
      if(!masks){
        brush=ringBrush(data.native[0]);initViews();sample();
        $('roiTools').disabled=false;
        initFunctional(data.levels.find(l=>l.ld===141).sphere.faces);
        if(isDatasetLesson()){
          requestAnimationFrame(()=>{
            if(isDatasetLesson())$('func141').scrollIntoView();
          });
        }
        loadWeights();
      }
      draw(true,true);
      functionalCode();code('c',roiData.c);code('rust',roiData.rs);
      updateCommand();
      $('detail').textContent='Selected vertices on each mesh. Counts depend on sampling density and do not measure cortical area.';
      $('note').textContent='Both examples call transfer twice, swapping source and destination for the return. Use --barycentric to carry fractional values across all four sampling steps. The default copies nearest-neighbor labels. With --round-trip, stdout contains returned A IDs and stderr reports the overlap.';
    }catch(error){
      $('roiTrace').textContent='Could not load the ROI example. '+error.message;
    }
  };
})();
