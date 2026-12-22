'use strict';

const renderObliquity=(()=>{
  const start=[112,64,108], width=300; // world mm across each sagittal panel
  const pitch=$('obPitch'), presets=all('[data-pitch]'), inputs=all('#obExperiment > .obConsole .obInputs input');
  const formButtons=all('[data-form]');
  let formMode='rust';
  const panels=all('#obExperiment > .obConsole .obViews figure'), rows=all('.obTable tbody tr');
  const colors=['#f9d06b','#68dfcd','#ff987e'];
  const slice=document.createElement('canvas');
  let ijk=start.slice(), data, volume, n, mid, lastI, loading=false, common=false;
  const point=(m,q)=>m.map(r=>r[3]+q[0]*r[0]+q[1]*r[1]+q[2]*r[2]);
  const ras=([x,y,z])=>[-x,-y,z];
  const triple=p=>p.map(v=>(Math.abs(v)<.005?0:v).toFixed(2)).join(', ');
  const distance=(p,q)=>Math.hypot(...p.map((v,i)=>v-q[i])).toFixed(2);
  const clamp=v=>Math.max(0,Math.min(n-1,Math.round(v)));

  function anatomy(){
    if(lastI===ijk[0])return;
    lastI=ijk[0];
    const g=slice.getContext('2d'), img=g.createImageData(n,n);
    for(let y=0,offset=0;y<n;y++)for(let x=0;x<n;x++){
      // Sagittal, A left and S up. The array remains in i-fastest order.
      const v=volume[lastI+n*(n-1-x+n*(n-1-y))];
      img.data.fill(1.95*v,offset,offset+3);
      img.data[offset+3]=v?255:0;
      offset+=4;
    }
    g.putImageData(img,0,0);
  }

  function draw(panel,index,m,pos){
    const canvas=panel.querySelector('canvas'), g=canvas.getContext('2d'), w=canvas.width;
    // Screen x = DICOM Y, screen y = -DICOM Z. Use the same matrix for picking.
    const center=point(m,[mid,mid,mid]);
    const grid=new DOMMatrix([-m[1][1],m[2][1],-m[1][2],m[2][2],center[1],-center[2]]);
    panel.inverse=grid.inverse();
    const tint=colors[index];
    g.save();
    g.fillStyle='#10191c';g.fillRect(0,0,w,w);
    g.translate(w/2,w/2);g.scale(w/width,w/width);
    g.save();
    g.transform(grid.a,grid.b,grid.c,grid.d,grid.e,grid.f);
    g.drawImage(slice,-n/2,-n/2,n,n);
    g.lineWidth=1;g.strokeStyle=tint+'a0';g.strokeRect(-n/2,-n/2,n,n);
    g.beginPath();
    for(let u=-64;u<=64;u+=32){
      g.moveTo(u,-mid);g.lineTo(u,mid);g.moveTo(-mid,u);g.lineTo(mid,u);
    }
    g.strokeStyle=tint+'30';g.lineWidth=.7;g.stroke();g.restore();
    g.setLineDash([3,4]);g.strokeStyle='#ffffff85';g.lineWidth=.9;
    g.beginPath();g.moveTo(-128,0);g.lineTo(128,0);g.moveTo(0,-128);g.lineTo(0,128);g.stroke();
    g.setLineDash([]);g.fillStyle='#f1f5f3';g.textAlign='center';g.textBaseline='middle';
    g.font='bold 14px monospace';
    for(const [l,x,y] of [['A',-137,0],['P',137,0],['S',0,-136],['I',0,137]])g.fillText(l,x,y);
    g.translate(pos[1],-pos[2]);
    g.beginPath();g.arc(0,0,4.5,0,Math.PI*2);
    for(let i=0;i<4;i++){g.moveTo(7,0);g.lineTo(17,0);g.rotate(Math.PI/2)}
    g.lineWidth=3.6;g.strokeStyle='#000b';g.stroke();g.lineWidth=1.8;g.strokeStyle=tint;g.stroke();
    g.restore();
    panel.querySelector('output').textContent=triple(ras(pos));
  }

  function bind(){
    formButtons.forEach(button=>button.onclick=()=>{
      formMode=button.dataset.form;
      displayForms();
    });
    $('obFormCenter').onclick=()=>{ijk=[mid,mid,mid];update()};
    $('obFormStart').onclick=()=>{ijk=start.slice();update()};
    code('obWriteC',formWriterC);
    code('obWriteRust',`use afni_io::prelude::*;

fn main() -> Result<()> {
    let input = "fixtures/tilt+orig.HEAD";
    let output = "tilt-rust.nii.gz";
    let data = VolumeDataset::open(input)?;
    let options = VolumeWriteOptions {
        overwrite: false,
        ..Default::default()
    };
    data.write_with_options(output, &options)?;

    let file = NiftiReader::open(output)?;
    let h = file.header();
    println!("qform {}, sform {}",
        h.qform_code, h.sform_code);

    if let (Some(q), Some(s)) =
        (h.qform_affine(), h.sform_affine())
    {
        for r in 0..3 {
            println!("q {:.6}  s {:.6}",
                q[r][3], s[r][3]);
        }
    }
    Ok(())
}`);

    presets.forEach(b=>b.onclick=()=>{pitch.value=b.dataset.pitch;update()});
    pitch.oninput=update;
    $('obRestore').onclick=()=>{pitch.value=data.angle;update();$('obExperiment').scrollIntoView()};
    $('obCenter').onclick=()=>{ijk=[mid,mid,mid];update()};
    $('obStart').onclick=()=>{ijk=start.slice();update()};
    $('obNative').onclick=()=>{common=false;update()};
    $('obCommon').onclick=()=>{common=true;update()};
    inputs.forEach((input,a)=>{
      input.oninput=()=>{
        if(input.value!==''&&input.validity.valid){ijk[a]=input.valueAsNumber;update()}
      };
      input.onchange=()=>{input.value=ijk[a]};
    });
    for(const panel of panels){
      const canvas=panel.querySelector('canvas');
      function pick(e){
        const r=canvas.getBoundingClientRect();
        const u=((e.clientX-r.left)/r.width-.5)*width, v=((e.clientY-r.top)/r.height-.5)*width;
        const {x,y}=panel.inverse.transformPoint({x:u,y:v});
        ijk[1]=clamp(mid-x);ijk[2]=clamp(mid-y);update();
      }
      canvas.onpointerdown=e=>{canvas.setPointerCapture(e.pointerId);pick(e)};
      canvas.onpointermove=e=>{if(canvas.hasPointerCapture(e.pointerId))pick(e)};
      canvas.onkeydown=e=>{
        const d={ArrowLeft:[1,1],ArrowRight:[1,-1],ArrowUp:[2,1],ArrowDown:[2,-1]}[e.key];
        if(!d)return;
        e.preventDefault();ijk[d[0]]=clamp(ijk[d[0]]+d[1]);update();
      };
    }
  }

  function comparison([card,real,imported],m){
    pressed([$('obNative'),$('obCommon')],Number(common));
    $('obPoint').textContent='IJK ['+ijk.join(', ')+']';
    const world=ras(real);
    const coords=[card,imported,real,world,world,[n-1-ijk[0],ijk[1],ijk[2]]];
    rows.forEach((row,i)=>{
      row.cells[1].textContent=i===5?'FSL scaled':i<3&&!common?'DICOM':'RAS+';
      row.cells[2].textContent=triple(i<3&&common?ras(coords[i]):coords[i]);
    });
    $('obSigns').textContent=common?
      'The three full world rows now agree. Reversing two signs changes the coordinate convention. Any remaining difference in the cardinal rows comes from the transform.':
      'AFNI DICOM increases toward left, posterior and superior. RAS+ increases toward right, anterior and superior. Flip the first two signs to compare the same physical point.';
    const origin=mat=>triple(ras(point(mat,[0,0,0])));
    $('obOrigins').textContent='HEAD card   '+origin(data.card)+'\nFull / NIfTI card   '+origin(m);
  }

  function displayForms(){
    const forms=lessonForms[formMode];
    const spaces={0:'disabled',1:'scanner',4:'MNI-152'};
    formButtons.forEach(b=>b.setAttribute('aria-pressed', b.dataset.form===formMode));
    $('obFormIJK').textContent='IJK ['+ijk.join(', ')+']';
    for(const key of ['s','q']){
      const [code,matrix]=forms[key], id='ob'+key.toUpperCase();
      $(id+'code').textContent=code+' · '+spaces[code];
      $(id+'form').textContent=code?triple(point(matrix,ijk))+' mm':'No coded position';
      $(id+'origin').textContent=code?'Origin  '+triple(matrix.map(row=>row[3])):'Use the full sform';
    }
    const [qc,q]=forms.q, [sc,s]=forms.s;
    $('obOutcome').textContent=!qc?'Shear needs the full affine':
      qc!==sc?'Two different reference spaces':
      distance(point(q,ijk),point(s,ijk))+' mm between reported positions';
    $('obSeparation').textContent={
      rust:'The 18° pitch keeps the voxel axes perpendicular. Rust can represent this grid with both forms. Select AFNI to compare the same voxel in the two exports.',
      afni:'AFNI writes the real HEAD transform in scanner coordinates. Select Center voxel to see where the rotation axis crosses the grid center, then try Off-center voxel.',
      shear:'This synthetic example adds 0.25 mm rightward per j step about the grid center. A quaternion cannot encode the resulting nonperpendicular axes. Rust keeps the shear in the sform and sets qform_code to 0.',
      dual:'This synthetic input has scanner coordinates in the qform and an MNI reference in the sform. Rust preserves both on the unchanged grid. The triples use different spaces, so subtracting them would not measure a positioning error.'
    }[formMode];
  }

  function examples(deg){
    const q=ijk.join(', ');
    const actual=point(data.real,ijk);
    $('obFiles').textContent=(deg===data.angle?'The slider matches the files.':'The slider simulates a different angle. The files stay at +18°.')+
      ' For IJK ['+q+'], expect the full transform to return ['+triple(ras(actual))+'] mm in RAS+.';
    $('obRestore').hidden=deg===data.angle;
    displayForms();
    $('obPython').textContent=[
      'from fsl.data.image import Image','import nibabel as nib','import nipy','',
      'path = "fixtures/tilt.nii.gz"','ijk = ['+q+']','header = nib.load(path)',
      'print((header.get_sform() @ [*ijk, 1])[:3])',
      'print((header.get_qform() @ [*ijk, 1])[:3])','image = Image(path)',
      'print((image.getAffine("voxel", "world") @ [*ijk, 1])[:3])',
      'print(nipy.load_image(path).coordmap(ijk))',
      'print((image.getAffine("voxel", "fsl") @ [*ijk, 1])[:3])'
    ].join('\n');
    snippets('int ijk[] = {'+q+'};\n'+obliqueBodies[0],
      'let ijk = ['+ijk.map(v=>v+'.0').join(', ')+'];\n'+obliqueBodies[1],
      'use afni_io::geometry::{dicom_to_ras, oblique_angle};\nuse afni_io::volume::{GridSpec, VolumeReader};');
    example('obliquity',ijk.join(' '));
    facts([['Files','2'],['Pitch','+18°'],['Voxel size','1 mm']]);
    $('detail').textContent='Full RAS+ at the file angle  ['+triple(ras(actual))+'] mm';
    $('note').textContent='Before comparing coordinates, check voxel order, the transform and the direction of each positive world axis.';
  }

  function update(){
    const deg=pitch.valueAsNumber, real=teachingAffine(data,deg);
    const imported=data.card.map((row,i)=>[...row.slice(0,3),real[i][3]]);
    const maps=[data.card,real,imported], positions=maps.map(m=>point(m,ijk));
    inputs.forEach((el,a)=>{if(el.valueAsNumber!==ijk[a])el.value=ijk[a]});
    presets.forEach(b=>b.setAttribute('aria-pressed',Number(b.dataset.pitch)===deg));
    $('obDeg').textContent=(deg>0?'+':'')+deg+'°';
    // Each column gives one voxel step. Translation has no effect on tilt.
    const angles=[0,1,2].map(i=>{
      const axis=real.map(row=>Math.abs(row[i]));
      const cosine=Math.max(...axis)/Math.hypot(...axis);
      return Math.round(Math.acos(Math.min(1,cosine))*180/Math.PI);
    });
    $('obMagnitude').textContent='Obliquity '+Math.max(...angles)+'°';
    $('obAxisAngles').textContent='Here i is '+angles[0]+'° from right, j is '+angles[1]+'° from anterior and k is '+angles[2]+'° from superior.';
    anatomy();
    panels.forEach((panel,i)=>{
      draw(panel,i,maps[i],positions[i]);
      if(i)panel.querySelector('small').textContent=distance(positions[i],positions[0])+' mm from original';
    });
    $('obAxes').setAttribute('transform','rotate('+deg+')');
    const c=(-real[1][1]).toFixed(3), s=Math.abs(real[2][1]).toFixed(3);
    $('obJ').textContent=c+' mm anterior'+(deg?' + '+s+' mm '+(deg>0?'superior':'inferior'):'');
    $('obK').textContent=c+' mm superior'+(deg?' + '+s+' mm '+(deg>0?'posterior':'anterior'):'');
    $('obInsight').textContent=!deg?
      'On a cardinal grid, each step follows a single anatomical axis. Apply +18° to see how a step along j picks up a superior component.':
      (ijk[1]===mid&&ijk[2]===mid?
        'This voxel lies on the rotation axis. Its full world position stays fixed while the directions of j and k change.':
        'The full grid pivots about the right–left axis through its center. Try Grid center, then reverse the pitch. The angle magnitude alone cannot tell you which way j points.');
    comparison(positions,real);
    examples(deg);
  }

  return async function render(){
    if(!data){
      if(loading)return;
      loading=true;
      try{
        ({data,volume}=await teachingVolume());
        n=data.size;mid=(n-1)/2;slice.width=slice.height=n;
        bind();
        initDeoblique(data,volume);
        $('obStatus').hidden=true;$('obExperiment').hidden=false;
      }catch(err){
        console.error(err);
        $('obStatus').textContent='Could not load the anatomy. Check coordinates-data.js and browser gzip support.';
        return;
      }
    }
    if(step===14){
      update();
      if(location.hash==='#lesson-15-deoblique')
        requestAnimationFrame(()=>$('deobLab').scrollIntoView());
    }
  };
})();
