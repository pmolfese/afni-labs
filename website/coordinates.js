'use strict';

async function decodeTeachingBrick(brick,length){
  const bytes=Uint8Array.from(atob(brick),c=>c.charCodeAt(0));
  const stream=new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'));
  const volume=new Uint8Array(await new Response(stream).arrayBuffer());
  if(volume.length!==length)throw Error('Unexpected volume length');
  return volume;
}

// Both coordinate lessons share one decoded anatomy and the same pitch model.
let teachingData;
function teachingVolume(){
  return teachingData??=(async()=>{
    if(!window.coordinateData)await new Promise((resolve,reject)=>{
      const script=document.createElement('script');
      script.src='coordinates-data.js?v=teaching3';
      script.onload=resolve;
      script.onerror=reject;
      document.head.append(script);
    });
    const data=window.coordinateData;
    const volume=await decodeTeachingBrick(data.brick,data.size**3);
    return {data,volume};
  })();
}

function teachingAffine(data,deg){
  if(deg===data.angle)return data.real;
  if(!deg)return data.card;
  const rad=deg*Math.PI/180,c=Math.cos(rad),s=Math.sin(rad);
  const [x,y,z]=data.card;
  return [x,y.map((v,i)=>c*v+s*z[i]),z.map((v,i)=>c*v-s*y[i])];
}

// One i-fastest, isotropic LPI grid. Display axial and coronal with L on
// screen left, sagittal with A on the left. Only the world transform changes.
const renderCoordinates=(()=>{
  const start=[112,64,108], axes='ijk', colors=['#ff8e73','#68dfcd','#f9d06b'];
  // Signed, one-based axis numbers describe increasing screen x and y.
  const planes=[['Axial',1,-2,'LRAP'],['Coronal',1,-3,'LRSI'],['Sagittal',-2,-3,'APSI']];
  let ijk=start.slice(), data, volume, loading=false;
  const angle=$('coordAngle');
  const signed=deg=>(deg>0?'+':'')+deg+'°';
  const views=[], inputs=[];
  const mm=v=>(Math.abs(v)<.005?0:v).toFixed(2);
  const apply=(matrix,p)=>matrix.map(row=>row[3]+row[0]*p[0]+row[1]*p[1]+row[2]*p[2]);
  const world=matrix=>apply(matrix,ijk);
  const fields=all('#coordLookup input'), directions=all('[data-space]');
  const flip=([x,y,z])=>[-x,-y,z];
  let space='ijk', target=null, editing=false, sampler;
  const offset=([i,j,k])=>i+data.size*(j+data.size*k);
  const axis=d=>Math.abs(d)-1;
  const orient=(d,v)=>d>0?v:data.size-1-v;
  const clamp=x=>Math.max(0,Math.min(data.size-1,Math.round(x)));

  async function load(){
    loading=true;
    try{
      ({data,volume}=await teachingVolume());
      build();
      $('coordStatus').hidden=true;
      if(step===13)renderMode();
    }catch(error){
      console.error(error);
      $('coordStatus').textContent='Unable to load the anatomy. Check coordinates-data.js and use a browser with gzip decompression support.';
    }
  }

  function build(){
    const n=data.size;
    sampler=createSampler(n,volume,()=>{
      ijk=sampler.nearest;
      update();
    });
    for(let a=0;a<3;a++){
      const label=tag('label',axes[a]),input=document.createElement('input');
      label.style.color=colors[a];
      Object.assign(input,{type:'number',min:0,max:n-1,step:1});
      input.oninput=()=>{
        if(input.value!==''&&input.validity.valid){ijk[a]=input.valueAsNumber;update()}
      };
      input.onchange=()=>{input.value=ijk[a]};
      label.append(input);$('coordInputs').append(label);inputs.push(input);
    }
    for(const [name,u,v,letters] of planes){
      const a=3-axis(u)-axis(v), figure=document.createElement('figure');
      const pane=tag('div','','coordPane'),canvas=document.createElement('canvas');
      const caption=document.createElement('figcaption'),index=document.createElement('span');
      caption.append(tag('b',name),index);
      canvas.width=canvas.height=3*n;
      canvas.tabIndex=0;
      canvas.setAttribute('aria-label',name+' crosshair. Use arrow keys to move.');
      pane.append(canvas);
      for(const l of letters)pane.append(tag('span',l));
      const slider=document.createElement('input');
      Object.assign(slider,{type:'range',min:0,max:n-1,step:1});
      slider.setAttribute('aria-label',name+' slice');
      slider.oninput=()=>{ijk[a]=slider.valueAsNumber;update()};
      figure.style.setProperty('--axis',colors[a]);
      figure.append(caption,pane,slider);$('coordSlices').append(figure);
      function pick(e){
        const r=canvas.getBoundingClientRect();
        ijk[axis(u)]=orient(u,clamp((e.clientX-r.left)*n/r.width-.5));
        ijk[axis(v)]=orient(v,clamp((e.clientY-r.top)*n/r.height-.5));
        update();
      }
      canvas.onpointerdown=e=>{
        if(e.button!==0||!e.isPrimary)return;
        canvas.setPointerCapture(e.pointerId);pick(e);
      };
      canvas.onpointermove=e=>{if(canvas.hasPointerCapture(e.pointerId))pick(e)};
      canvas.onkeydown=e=>{
        const dir={ArrowLeft:-u,ArrowRight:u,ArrowUp:-v,ArrowDown:v}[e.key];
        if(!dir)return;
        e.preventDefault();
        ijk[axis(dir)]=clamp(ijk[axis(dir)]+Math.sign(dir));update();
      };
      const slice=document.createElement('canvas');
      slice.width=slice.height=n;
      const raster=slice.getContext('2d'),pixels=raster.createImageData(n,n);
      let previous=-1;
      views.push(()=>{
        slider.value=ijk[a];index.textContent=axes[a]+' = '+ijk[a];
        if(previous!==ijk[a]){
          const p=ijk.slice(),rgba=pixels.data;
          for(let y=0,t=0;y<n;y++){
            p[axis(v)]=orient(v,y);
            for(let x=0;x<n;x++){
              p[axis(u)]=orient(u,x);
              const intensity=volume[offset(p)]*1.95;
              rgba[t++]=intensity;rgba[t++]=intensity;rgba[t++]=intensity;rgba[t++]=255;
            }
          }
          raster.putImageData(pixels,0,0);
          previous=ijk[a];
        }
        const g=canvas.getContext('2d'),w=canvas.width;
        g.drawImage(slice,0,0,w,w);
        const x=3*orient(u,ijk[axis(u)])+1.5,y=3*orient(v,ijk[axis(v)])+1.5;
        g.lineWidth=2;g.shadowColor='#000';g.shadowBlur=3;
        g.strokeStyle=colors[axis(u)];g.beginPath();
        g.moveTo(x,0);g.lineTo(x,Math.max(0,y-9));g.moveTo(x,Math.min(w,y+9));g.lineTo(x,w);g.stroke();
        g.strokeStyle=colors[axis(v)];g.beginPath();
        g.moveTo(0,y);g.lineTo(Math.max(0,x-9),y);g.moveTo(Math.min(w,x+9),y);g.lineTo(w,y);g.stroke();
        g.strokeStyle='#fff';g.beginPath();g.arc(x,y,7,0,2*Math.PI);g.stroke();
        if(space==='sample'){
          // Four corners of this slice's 2 × 2 neighborhood.
          const origin=d=>3*orient(d,sampler.base[axis(d)]+(d<0?1:0));
          g.strokeStyle='#f9d06b';
          g.strokeRect(origin(u),origin(v),6,6);
        }
      });
    }
    for(const button of directions)button.onclick=()=>{
      const next=button.dataset.space;
      if(space===next)return;
      if(next==='sample'){
        const fraction=target?apply(inverse(transform(angle.valueAsNumber)),target):null;
        const atStart=ijk.every((v,a)=>v===start[a]);
        sampler.begin(fraction?fraction.map(v=>Math.max(0,Math.min(n-1,v))):atStart?null:ijk);
        ijk=sampler.nearest;
        target=null;
      }else if(space==='sample'&&next!=='ijk'){
        target=apply(transform(angle.valueAsNumber),sampler.point).map(v=>Number(v.toFixed(9)));
      }
      if(next==='sample'||space==='sample')
        history.replaceState(null,'',next==='sample'?'#lesson-14-sample':'#lesson-14');
      space=next;
      if(space==='ijk')target=null;
      showTarget();
      update(!target);
    };
    $('coordLookup').oninput=()=>{
      editing=true;
      pendingMessage();
    };
    $('coordLookup').onsubmit=e=>{
      e.preventDefault();
      const point=fields.map(field=>field.valueAsNumber);
      const bad=point.findIndex(v=>!Number.isFinite(v));
      if(bad>=0){
        $('coordResult').classList.add('invalid');
        $('coordResult').textContent='Enter a finite number for X, Y and Z in millimeters. The crosshair has not moved.';
        fields[bad].focus();
        return;
      }
      editing=false;
      target=space==='ras'?flip(point):point;
      update(false);
    };
    angle.disabled=false;
    angle.value=data.angle;
    angle.oninput=()=>update(false);
    for(const button of all('[data-affine]'))button.onclick=()=>{
      angle.value=button.dataset.affine==='real'?data.angle:0;
      update(false);
    };
    $('coordCenter').onclick=()=>{
      ijk.fill((n-1)/2);
      if(space==='sample')sampler.begin(ijk);
      update();
    };
    $('coordReset').onclick=()=>{
      if(space==='sample')history.replaceState(null,'','#lesson-14');
      space='ijk';ijk=start.slice();angle.value=data.angle;update();
    };
  }

  function renderMode(){
    if(location.hash==='#lesson-14-sample'&&space!=='sample'){
      space='sample';
      target=null;
      sampler.begin();
      ijk=sampler.nearest;
    }else if(location.hash!=='#lesson-14-sample'&&space==='sample'){
      space='ijk';
    }
    // Draw IJK and sample views on entry, even before the first user action.
    update(!target);
  }

  // Keep a single DICOM target. Changing convention only flips X and Y.
  function showTarget(){
    editing=false;
    if(!target||space==='ijk')return;
    const point=space==='ras'?flip(target):target;
    fields.forEach((field,i)=>{field.value=point[i]});
  }

  function pendingMessage(){
    $('coordResult').classList.remove('invalid');
    $('coordResult').textContent='Press Enter or select Move crosshair to apply your edits. The slices and code still use the previous point.';
  }

  // This fixture has no X coupling. Invert its YZ block explicitly so the
  // stored, float-rounded 18° coefficients need not be exactly orthonormal.
  function inverse(matrix){
    const [[a,,,tx],[,b,c,ty],[,d,e,tz]]=matrix;
    const det=b*e-c*d;
    return [[1/a,0,0,-tx/a],[0,e/det,-c/det,(c*tz-e*ty)/det],
      [0,-d/det,b/det,(d*ty-b*tz)/det]];
  }

  function lookup(matrix,manual){
    const reverse=space==='dicom'||space==='ras';
    const sampling=space==='sample';
    for(const b of directions)b.setAttribute('aria-pressed',b.dataset.space===space);
    $('coordHint').hidden=space!=='ijk';
    $('sampleInputs').hidden=$('sampleLab').hidden=$('sampleSummary').hidden=!sampling;
    $('coordExplain').hidden=sampling;
    const sampleButton=directions.find(b=>b.dataset.space==='sample');
    sampleButton.disabled=false;
    $('coordLookup').hidden=$('coordResult').hidden=!reverse;
    if(!reverse){target=null;return null}
    $('coordUnits').textContent=space.toUpperCase()+' (mm)';
    if(manual){
      target=world(matrix).map(v=>Number(v.toFixed(6)));
      showTarget();
    }
    const inv=inverse(matrix),fraction=apply(inv,target);
    const rounded=fraction.map(v=>Math.floor(v+0.5));
    const inside=rounded.every(v=>v>=0&&v<data.size);
    sampleButton.disabled=!fraction.every(v=>v>=-0.000001&&v<=data.size-1+0.000001);
    const result=$('coordResult');
    result.classList.toggle('invalid',!inside);
    const indices=fraction.map(v=>(Math.abs(v)<.0005?0:v).toFixed(3)).join(', ');
    if(!inside){
      result.textContent='Outside this volume at the current pitch. Fractional IJK ['+indices+']. The crosshair stays at ['+ijk.join(', ')+'].';
    }else{
      ijk=rounded;
      const error=Math.hypot(...world(matrix).map((v,i)=>v-target[i]));
      result.replaceChildren('Fractional IJK ',tag('strong','['+indices+']'),
        ' → voxel ',tag('strong','['+ijk.join(', ')+']'),' · '+error.toFixed(3)+' mm from its center. Changing pitch keeps the entered point fixed.');
    }
    if(sampleButton.disabled)result.append(' Sample IJK needs a point between the outer voxel centers.');
    if(editing)pendingMessage();
    return {inv,indices};
  }

  // The fixture's center is DICOM (0,0,0). Pitch around RAS +X
  // mixes DICOM Y and Z, including the affine's translation column.
  const transform=deg=>teachingAffine(data,deg);

  function diagram(card,real,deg){
    $('coordTiltGrid').setAttribute('transform','rotate('+deg+')');
    for(const [id,point,end] of [['coordCardDot',card,1],['coordRealDot',real,2]]){
      const dot=$(id);
      dot.setAttribute('cx',point[1]);dot.setAttribute('cy',-point[2]);
      $('coordShift').setAttribute('x'+end,point[1]);
      $('coordShift').setAttribute('y'+end,-point[2]);
    }
    const dy=real[1]-card[1],dz=real[2]-card[2],distance=Math.hypot(dy,dz);
    $('coordDistance').textContent=mm(distance)+' mm from cardinal';
    $('coordDelta').textContent=!deg?'At 0° the grids coincide. Every voxel has its cardinal coordinates.':
      distance<.005?'This voxel lies on the rotation axis. Both transforms give the same position.':
      'At '+signed(deg)+' relative to cardinal, DICOM Y changes by '+mm(dy)+' mm and Z by '+mm(dz)+' mm. X stays fixed.';
  }

  function update(manual=true){
    const deg=angle.valueAsNumber, matrix=transform(deg);
    const mode=deg===data.angle?'real':deg===0?'card':'custom';
    const found=lookup(matrix,manual);
    if(space==='sample'){
      sampler.follow(ijk);
      ijk=sampler.nearest;
    }
    const xyz=world(matrix),ras=flip(xyz);
    $('coordDegrees').textContent=signed(deg);
    angle.setAttribute('aria-valuetext',deg+' degrees');
    for(const b of all('[data-affine]'))b.setAttribute('aria-pressed',b.dataset.affine===mode);
    if(manual||found){
      inputs.forEach((input,a)=>{if(input.valueAsNumber!==ijk[a])input.value=ijk[a]});
      views.forEach(draw=>draw());
    }
    for(const [id,values] of [['coordDicom',xyz],['coordRas',ras]]){
      $(id).replaceChildren(...values.map((v,a)=>{
        const unit=tag('span',mm(v));
        unit.prepend(tag('small','XYZ'[a]));return unit;
      }));
    }
    if(space==='sample')return sampler.draw();
    diagram(world(data.card),xyz,deg);
    $('coordMatrixName').textContent=found?'DICOM → IJK at '+signed(deg):mode==='real'?'IJK_TO_DICOM_REAL':mode==='card'?'Cardinal IJK → DICOM':'IJK → DICOM at '+signed(deg);
    $('coordMatrix').replaceChildren(...(found?found.inv:matrix).flatMap((row,r)=>row.map((value,c)=>
      tag(c<3&&r!==c&&value?'strong':'span',Number.isInteger(value)?String(value):value.toFixed(3)))));
    $('coordProduct').textContent=found?'× ['+target.join(', ')+', 1]\n= ['+found.indices+']':
      '× ['+ijk.join(', ')+', 1]\n= ['+xyz.map(mm).join(', ')+'] mm';
    $('coordEquation').textContent=found?
      (space==='ras'?'Flip RAS X and Y to obtain DICOM. ':'')+'Multiply [X, Y, Z, 1] by the inverse affine. Round each fractional index to the nearest voxel, with half steps going to the higher index.':
      'Each row multiplies [i, j, k, 1]. The last column sets the origin. To get RAS, reverse the signs of DICOM X and Y and keep Z.';
    $('coordCodeTitle').textContent=found?'Find the voxel from '+space.toUpperCase()+' coordinates':mode==='custom'?'Apply '+signed(deg)+' of pitch to the cardinal coordinates':'Read the transform from the header';
    $('coordMethod').textContent=found?
      (mode==='custom'?'Undo the simulated pitch first. ':'')+'C subtracts the DICOM shift before multiplying by the inverse matrix. Rust takes RAS coordinates in world_to_ijk(). Both check the rounded voxel against the volume bounds.':mode==='custom'?
      'The teaching volume is centered at DICOM (0, 0, 0). Both examples rotate its cardinal Y and Z about that origin. The matrix above combines those two steps. The file keeps its original 18° header.':mode==='real'?
      'The real transform includes the tilt. C gives you a 3 × 3 matrix and a shift. Rust reads both from the same AFNI header and builds a grid in RAS.':
      'The cardinal transform uses ORIENT_SPECIFIC, DELTA and ORIGIN. Compare its diagonal matrix with the highlighted terms in oblique mode.';
    examples(mode,deg);
    facts([['Voxel value',volume[offset(ijk)]],['Linear index',offset(ijk)],['Obliquity',Math.abs(deg)+'°']]);
    $('detail').textContent='I varies fastest. The stored offset is '+ijk[0]+' + '+data.size+' × ('+ijk[1]+' + '+data.size+' × '+ijk[2]+'). Both transforms read this same voxel.';
    $('note').textContent=found?'The readouts below the slices show the selected voxel center. Entered millimeters may fall between centers. An out-of-bounds request leaves the previous voxel selected.':
      'The masked brain volume is cardinal. This teaching copy uses a centered origin and simulated pitch. Switching transforms leaves the voxel array untouched.';
  }

  function examples(mode,deg){
    const file='fixtures/tilt+orig.HEAD';
    const cTransform=mode==='real'?
      'if (!ISVALID_MAT44(ds->daxes->ijk_to_dicom_real)) {\n    DSET_delete(ds);\n    return 1;\n}\nTHD_dicom_real_xform(ds, &m, &shift);':
      'THD_dicom_card_xform(ds, &m, &shift);';
    const rustTransform=mode==='real'?'header.ijk_to_dicom_real()\n    .ok_or("Missing real affine")?':'header.ijk_to_dicom_cardinal()?';
    const custom=mode==='custom';
    if(target)return inverseExamples(file,custom?deg:mode,cTransform,rustTransform);
    const cPitch=custom?`
// Rotate about the DICOM origin.
double rad = ${deg}.0 * acos(-1.0) / 180.0;
double y = xyz[1], z = xyz[2];
xyz[1] = cos(rad)*y + sin(rad)*z;
xyz[2] = cos(rad)*z - sin(rad)*y;
`:'';
    const rustPitch=custom?`
// Rotate about the DICOM origin.
let (s, c) = (${deg}.0_f64).to_radians().sin_cos();
let (y, z) = (c*y + s*z, c*z - s*y);
let ras = flip_xy([x, y, z]);
`:'';
    snippets(`char path[] = "${file}";
THD_3dim_dataset *ds = THD_open_dataset(path);
if (!ISVALID_DSET(ds)) return 1;

int ijk[] = {${ijk.join(', ')}};
THD_dmat33 m;
THD_dfvec3 shift;
${cTransform}

double xyz[3];
for (int r = 0; r < 3; r++) {
    xyz[r] = shift.xyz[r];
    for (int c = 0; c < 3; c++)
        xyz[r] += m.mat[r][c] * ijk[c];
}${cPitch}
printf("DICOM %.2f %.2f %.2f\\n",
       xyz[0], xyz[1], xyz[2]);
printf("RAS %.2f %.2f %.2f\\n",
       -xyz[0], -xyz[1], xyz[2]);
DSET_delete(ds);`,`let path = "${file}";
let reader = VolumeReader::open(path)?;
let header = reader.afni_header()
    .ok_or("Expected AFNI header")?;

let ijk = [${ijk.map(x=>x+'.0').join(', ')}];
let m = ${rustTransform};

let grid = GridSpec::new(
    reader.dimensions(),
    dicom_to_ras(&m),
)?;
let ras = grid.ijk_to_world(ijk)?;
let [x, y, z] = flip_xy(ras);${rustPitch}
println!("DICOM {x:.2} {y:.2} {z:.2}");
println!("RAS {:.2} {:.2} {:.2}",
         ras[0], ras[1], ras[2]);`,
      'use afni_io::geometry::{dicom_to_ras, flip_xy};\nuse afni_io::volume::{GridSpec, VolumeReader};',
      custom?'#include <math.h>\n':'');
    example('coordinates',file+' '+ijk.join(' ')+' '+(custom?deg:mode));
  }
  function inverseExamples(file,mode,cTransform,rustTransform){
    const point=space==='ras'?flip(target):target;
    const values=point.map(v=>/[.e]/i.test(String(v))?String(v):v+'.0').join(', ');
    const custom=typeof mode==='number';
    const toDicom=space==='ras'?`
// RAS to DICOM
p.xyz[0] = -p.xyz[0];
p.xyz[1] = -p.xyz[1];`:'';
    const cUndo=custom?`
// Undo pitch in DICOM.
double rad = ${mode}.0 * acos(-1.0) / 180.0;
double y = p.xyz[1], z = p.xyz[2];
p.xyz[1] = cos(rad)*y - sin(rad)*z;
p.xyz[2] = sin(rad)*y + cos(rad)*z;`:'';
    const rustUndo=custom?`
// Undo pitch in RAS.
let (s, c) = (${mode}.0_f64).to_radians().sin_cos();
let [x, y, z] = ras;
let ras = [x, c*y + s*z, c*z - s*y];`:'';
    snippets(`char path[] = "${file}";
THD_3dim_dataset *ds = THD_open_dataset(path);
if (!ISVALID_DSET(ds)) return 1;
int size[] = {DSET_NX(ds), DSET_NY(ds), DSET_NZ(ds)};
THD_dmat33 m;
THD_dfvec3 shift;
${cTransform}
DSET_delete(ds);

THD_dfvec3 p;  // ${space.toUpperCase()} mm
LOAD_DFVEC3(p, ${values});${toDicom}${cUndo}

if (DMAT_DET(m) == 0) return 1;
THD_dmat33 inv = DMAT_INV(m);
THD_dfvec3 q = VECSUB_DMAT(inv, p, shift);
printf("Fractional %.3f %.3f %.3f\\n",
       q.xyz[0], q.xyz[1], q.xyz[2]);
int ijk[3];
for (int n = 0; n < 3; n++) {
    double v = floor(q.xyz[n] + 0.5);
    if (!(v >= 0 && v < size[n])) {
        fprintf(stderr, "Outside volume\\n");
        return 1;
    }
    ijk[n] = (int)v;
}
printf("IJK %d %d %d\\n", ijk[0], ijk[1], ijk[2]);`,
    `let path = "${file}";
let reader = VolumeReader::open(path)?;
let header = reader.afni_header()
    .ok_or("Expected AFNI header")?;
let m = ${rustTransform};
let grid = GridSpec::new(
    reader.dimensions(),
    dicom_to_ras(&m),
)?;

let ${space} = [${values}]; // mm${space==='dicom'?'\nlet ras = flip_xy(dicom);':''}${rustUndo}

let q = grid.world_to_ijk(ras)?;
println!("Fractional {:.3} {:.3} {:.3}",
         q[0], q[1], q[2]);
if !q.iter().all(|v| v.is_finite()) {
    return Err("Invalid coordinates".into());
}
let [i, j, k] = q.map(|v| (v + 0.5).floor() as i64);
grid.linear_index(i, j, k)?;
println!("IJK {i} {j} {k}");`,
    'use afni_io::geometry::'+(space==='dicom'?'{dicom_to_ras, flip_xy}':'dicom_to_ras')+';\nuse afni_io::volume::{GridSpec, VolumeReader};',
    '#include <math.h>\n');
    example('coordinates',[file,...point,mode,space].join(' '));
  }
  return ()=>{
    if(views.length===3)return renderMode();
    if(!loading)load();
    examples('real');
    facts([]);$('detail').textContent='';$('note').textContent='';
  };
})();
