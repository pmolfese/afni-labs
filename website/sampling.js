'use strict';

// Lesson 14. The offline WebAssembly adapter borrows one i-fastest frame.
function createSampler(size,volume,onChange){
  let core;
  const demo=[111.25,70.6,111.4], axes='ijk';
  const fields=all('#sampleInputs input'), sliders=[],planes=[],tiles=[],rows=[];
  const fmt=(x,d=3)=>Number(x.toFixed(d)).toString();
  let point,base,sliderBase,f,corners,nearest,nn,linear,selected;

  function set(q,keepSliders=false){
    if(!core){
      const bytes=Uint8Array.from(atob(samplingWasm),c=>c.charCodeAt(0));
      core=new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
      const frame=core.init(size);
      new Float32Array(core.memory.buffer,frame,volume.length).set(volume);
    }
    point=q.slice();
    const address=core.sample(...q);
    // Two values, nearest IJK and eight corner rows from tools/sampling-wasm/lib.rs.
    if(!address)throw Error("Outside sampling grid");
    const result=new Float64Array(core.memory.buffer,address,5+8*5);
    [nn,linear]=result;
    nearest=Array.from(result.subarray(2,5));
    base=Array.from(result.subarray(5,8));
    if(!keepSliders)sliderBase=base;
    f=q.map((v,a)=>Math.fround(v)-base[a]);
    corners=Array.from({length:8},(_,n)=>{
      const [i,j,k,value,weight]=result.subarray(5+5*n,10+5*n);
      const pos=[i,j,k];
      const factors=f.map((t,a)=>pos[a]===base[a]?1-t:t);
      return {pos,factors,weight,value,product:weight*value,nn:pos.every((v,a)=>v===nearest[a])};
    });
    selected=corners.findIndex(r=>r.nn);
  }

  function change(q,keepSliders=false){
    set(q,keepSliders);
    onChange();
  }
  $('sampleInputs').onsubmit=e=>{
    e.preventDefault();
    change(fields.map(field=>field.valueAsNumber));
  };
  $('sampleExample').onclick=()=>change(demo);
  $('sampleHalf').onclick=()=>change(base.map(v=>v+0.5));
  $('sampleCenter').onclick=()=>change(nearest);
  fields.forEach((field,a)=>{
    field.max=size-1;
    const label=tag('label',''),title=tag('span',''),control=document.createElement('input');
    Object.assign(control,{type:'range',min:0,max:1,step:0.001});
    control.setAttribute('aria-label',axes[a]+' fraction');
    control.oninput=()=>{
      const next=point.slice();
      next[a]=Number((sliderBase[a]+control.valueAsNumber).toFixed(3));
      change(next,true); // Hold the slider range even at its upper endpoint.
    };
    label.append(title,control);
    $('sampleSliders').append(label);
    sliders.push({title,control});
  });

  for(let k=0;k<2;k++){
    const plane=tag('div',''),title=tag('b',''),grid=tag('div','','sampleGrid');
    // Match the axial view. i increases to the right and j increases upward.
    for(const index of [2,3,0,1]){
      const n=index+k*4,tile=tag('button','');
      tile.append(tag('b',''),tag('span',''));
      tile.onclick=()=>select(n);
      grid.append(tile);
      tiles[n]=tile;
    }
    const dot=tag('i','');
    grid.append(dot);
    plane.append(title,grid);
    $('samplePlanes').append(plane);
    planes.push({title,dot});
  }
  for(let n=0;n<8;n++){
    const row=tag('button','','sampleRow');
    for(let a=0;a<4;a++)row.append(tag('span',''));
    row.onclick=()=>select(n);
    $('sampleRows').append(row);
    rows.push(row);
  }

  function select(n){
    selected=n;
    pressed(rows,n);
    pressed(tiles,n);
    const r=corners[n];
    $('sampleBreakdown').replaceChildren(
      tag('b','Voxel ['+r.pos.join(', ')+']'+(r.nn?' · nearest':'')),
      tag('span',r.factors.map(v=>fmt(v,5)).join(' × ')+' ≈ '+r.weight.toFixed(5)),
      tag('span',r.value+' × '+r.weight.toFixed(5)+' ≈ '+r.product.toFixed(4))
    );
  }

  function draw(){
    $('sampleSummary').replaceChildren('Nearest neighbor ',tag('strong',String(nn)),
      ' at ['+nearest.join(', ')+'] · Trilinear ',tag('strong',linear.toFixed(4)),
      ' · The slices and millimeter readouts follow the nearest center.');
    $('sampleNearest').textContent=nn;
    $('sampleLinear').textContent=linear.toFixed(4);
    $('sampleTotal').textContent=corners.reduce((sum,r)=>sum+r.product,0).toFixed(4);
    $('sampleWeight').textContent=corners.reduce((sum,r)=>sum+r.weight,0).toFixed(5);
    sliders.forEach(({title,control},a)=>{
      fields[a].value=point[a];
      const fraction=point[a]-sliderBase[a];
      title.textContent=axes[a]+' = '+sliderBase[a]+' + '+fmt(fraction,5);
      control.value=fraction;
    });
    planes.forEach(({title,dot},k)=>{
      title.textContent='k = '+(base[2]+k)+' · '+fmt(100*(k?f[2]:1-f[2]),2)+'%';
      dot.style.left=(25+50*f[0])+'%';
      dot.style.top=(75-50*f[1])+'%';
    });
    corners.forEach((r,n)=>{
      const tile=tiles[n],row=rows[n];
      const label='['+r.pos.join(', ')+']';
      tile.firstChild.textContent=r.value;
      tile.lastChild.textContent=fmt(r.weight*100,3)+'%';
      tile.style.setProperty('--weight',Math.sqrt(r.weight));
      tile.setAttribute('aria-label','Voxel '+label+', intensity '+r.value+', weight '+r.weight.toFixed(5)+(r.nn?', nearest':''));
      tile.classList.toggle('nearest',r.nn);
      row.classList.toggle('nearest',r.nn);
      [label,r.value,r.weight.toFixed(5),r.product.toFixed(4)].forEach((v,a)=>{row.children[a].textContent=v});
    });
    select(selected);
    const path='fixtures/tilt+orig.HEAD';
    const values=point.map(v=>Number.isInteger(v)?v+'.0':String(v)).join(', ');
    snippets('char path[] = "'+path+'";\nfloat q[] = {'+values+'};\n\n'+sampleBodies[0],
      'let path = "'+path+'";\nlet q: [f32; 3] = ['+values+'];\n\n'+sampleBodies[1],
      'use afni_core::sampling::VolumeSampler;\nuse afni_io::volume::VolumeReader;', '#include <math.h>\n');
    example('sample_volume',path+' '+point.join(' '));
    $('coordCodeTitle').textContent='Sample sub-brick 0 at fractional IJK';
    $('coordMethod').textContent='GA_interp_NN maps to nearest_neighbor() and GA_interp_linear maps to trilinear(). The viewer runs these afni-core methods through WebAssembly. Select a square to inspect the rows returned by trilinear_corners().';
    facts([['Nearest',nn],['Trilinear',linear.toFixed(4)],['Weight sum',$('sampleWeight').textContent]]);
    $('detail').textContent='Nearest neighbor preserves discrete labels. Trilinear interpolation suits continuous intensities. At a half step, nearest neighbor picks the higher index on that axis.';
    $('note').textContent='Both trilinear implementations blend float values along i, then j, then k. The table sums eight products in double precision, so the final digits can differ slightly.';
  }

  return {
    begin(q){set(q||demo)},
    get point(){return point},
    get base(){return base},
    get nearest(){return nearest.slice()},
    // Translate the fractional offset with the integer crosshair.
    follow(ijk){
      if(ijk.some((v,a)=>v!==nearest[a]))set(point.map((v,a)=>
        Math.max(0,Math.min(size-1,Number((v+ijk[a]-nearest[a]).toPrecision(14))))));
    },
    draw
  };
}
