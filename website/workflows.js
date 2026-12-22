// The static guide uses the same i-fastest voxel order as AFNI.
let nx,ny,nz,volume,maskData;
const sliceCanvases=all('#slices canvas');
const marker={};
function selectMaskVolume(){
  const brain=$('maskInput').value==='brain';
  maskData=brain?processing.brain:processing.phantom;
  [nx,ny,nz]=maskData.dims;
  volume=Uint8Array.from(atob(maskData.voxels),c=>c.charCodeAt(0));
  for(const canvas of sliceCanvases){canvas.width=nx;canvas.height=ny}
  $('slice').max=nz-1;$('slice').value=nz/2;
  marker.i=brain?28:4;marker.j=brain?35:8;
  $('maskDims').textContent=(brain?'Subject A · 3 mm':'Phantom · 2 mm')+' · '+maskData.dims.join(' × ');
}
selectMaskVolume();
$('maskInput').onchange=()=>{selectMaskVolume();renderLesson()};
let currentMask;
function inspectVoxel(){
  const k=Number($('slice').value),{i,j}=marker,index=i+nx*(j+ny*k);
  for(const dot of all('#slices i')){
    dot.style.left=(i+.5)*100/nx+'%';
    dot.style.top=(j+.5)*100/ny+'%';
  }
  const value=volume[index],bit=currentMask[index];
  $('voxel').textContent='('+[i,j,k].join(', ')+') · '+value+' × '+bit+' = '+value*bit;
}
for(const canvas of sliceCanvases){
  canvas.onclick=e=>{
    const rect=canvas.getBoundingClientRect();
    marker.i=Math.max(0,Math.min(nx-1,Math.floor((e.clientX-rect.left)*nx/rect.width)));
    marker.j=Math.max(0,Math.min(ny-1,Math.floor((e.clientY-rect.top)*ny/rect.height)));
    inspectVoxel();
  };
  canvas.onkeydown=e=>{
    if(!e.key.startsWith('Arrow'))return;
    e.preventDefault();
    marker.i=Math.max(0,Math.min(nx-1,marker.i+(e.key==='ArrowRight')-(e.key==='ArrowLeft')));
    marker.j=Math.max(0,Math.min(ny-1,marker.j+(e.key==='ArrowDown')-(e.key==='ArrowUp')));
    inspectVoxel();
  };
}
$('minimum').oninput=()=>{
  if(+$('minimum').value>+$('maximum').value)$('maximum').value=$('minimum').value;
  renderLesson();
};
$('maximum').oninput=()=>{
  if(+$('minimum').value>+$('maximum').value)$('minimum').value=$('maximum').value;
  renderLesson();
};
function drawSlices(k){
  const start=nx*ny*k;
  sliceCanvases.forEach((canvas,panel)=>{
    const ctx=canvas.getContext('2d'),image=ctx.createImageData(nx,ny);
    for(let p=0;p<nx*ny;p++){
      const v=volume[start+p],bit=currentMask[start+p];
      const gray=16+1.55*v*(panel===2?bit:1);
      const rgb=panel===1?(bit?[245,126,66]:[16,22,23]):[gray,gray+4,gray+5];
      image.data.set([...rgb,255],4*p);
    }
    ctx.putImageData(image,0,0);
  });
  inspectVoxel();
  const count=currentMask.subarray(start,start+nx*ny).reduce((total,v)=>total+v,0);
  $('maskSummary').textContent='Slice '+k+' · '+count.toLocaleString('en-US')+' of '+(nx*ny).toLocaleString('en-US')+' selected';
}
function renderMask(auto){
  const k=Number($('slice').value);
  $('sliceValue').textContent=k;
  const brain=maskData===processing.brain;
  const file=brain?'fixtures/brain-3mm.nii':'fixtures/phantom.nii';
  if(brain)$('lessonText').textContent=auto?
    'This input is already brain-masked. Change the clip fraction to see what additional tissue is excluded. Switch to the phantom to explore island removal.':
    'Select an intensity range on the 3 mm copy of Subject A’s brain. Inspect a voxel, then compare the mask with automasking.';
  let c='char name[] = "'+file+'";\nTHD_3dim_dataset *ds = THD_open_dataset(name);\nif (!ISVALID_DSET(ds)) return 1;\n';
  let rs='let name = "'+file+'";\n',imports;
  if(auto){
    const clip=+$('clip').value,gradual=+$('gradual').value;
    const fraction=(clip/10).toFixed(1),result=maskData.auto[clip+'-'+gradual];
    $('clipValue').textContent=fraction;
    const bits=atob(result.bits);
    currentMask=volume.map((_,i)=>(bits.charCodeAt(i>>3)>>(7-(i&7)))&1);
    c+='DSET_load(ds);\nif (!DSET_LOADED(ds)) { DSET_delete(ds); return 1; }\n'+
       'THD_automask_set_clipfrac('+fraction+'f);\nTHD_automask_set_gradualize('+gradual+');\nbyte *mask = THD_automask(ds);';
    imports='use afni_core::automask::{\n    automask_frames, AutomaskOptions, FrameCombination,\n};\nuse afni_io::volume::VolumeReader;';
    rs+='let mut reader = VolumeReader::open(name)?;\nlet frame: Vec<f64> = reader.frame(0)?\n    .into_iter().map(f64::from).collect();\n'+
      'let opts = AutomaskOptions {\n    clip_fraction: '+fraction+',\n    gradual: '+Boolean(gradual)+',\n    ..Default::default()\n};\n'+
      'let result = automask_frames(\n    &[&frame], reader.dimensions(),\n    FrameCombination::MeanAbsolute, opts,\n)?;\n'+
      'let n = result.mask.iter().filter(|&&v| v).count();\nprintln!("{n}");';
    facts([['Global clip',result.clip.toFixed(2)],['Before cleanup',result.initial.toLocaleString('en-US')],['Final',result.count.toLocaleString('en-US')]]);
    $('detail').textContent=(gradual?'Gradual thresholds '+result.low.toFixed(2)+'–'+result.high.toFixed(2):'Fixed threshold '+result.clip.toFixed(2))+' · Counts cover the full volume';
    $('note').textContent='Clip fraction scales a histogram estimate. Gradual mode varies the threshold across the volume. Cleanup can remove islands and fill holes. The C setters affect the process. Rust passes options for this call.';
    example('automask',file+' '+fraction+' '+gradual);
  }else{
    const bounded=$('maskRule').value==='range';
    const lo=bounded?+$('minimum').value:1,hi=bounded?+$('maximum').value:0;
    $('minimumValue').textContent=lo;$('maximumValue').textContent=hi;
    currentMask=volume.map(v=>Number(v!==0&&(!bounded||(lo<=v&&v<=hi))));
    const n=currentMask.reduce((total,v)=>total+v,0);
    c+='byte *mask = THD_makemask(ds, 0, '+lo+'.0f, '+hi+'.0f);';
    imports=bounded?'use afni_io::volume::{VolumeMask, VolumeReader};':'use afni_io::volume::VolumeMask;';
    rs+=bounded?
      'let mut reader = VolumeReader::open(name)?;\nlet keep = reader.frame(0)?.into_iter()\n'+
      '    .map(|v| v != 0.0 && ('+lo+'.0..='+hi+'.0).contains(&v))\n    .collect();\nlet mask = VolumeMask::new(reader.grid(), keep)?;':
      'let mask = VolumeMask::read(name)?;';
    rs+='\nprintln!("{}", mask.count());';
    facts([['Selected',n.toLocaleString('en-US')],['Excluded',(volume.length-n).toLocaleString('en-US')],['Kept',(100*n/volume.length).toFixed(1)+'%']]);
    $('detail').textContent='Full volume · '+(bounded?lo+' ≤ value ≤ '+hi+' · Zero always excluded':'All nonzero values');
    $('note').textContent=bounded?'THD_makemask includes both bounds and skips zero. The Rust predicate matches this unscaled float fixture. Scaled integer datasets have additional rounding rules in AFNI.':'In AFNI a lower bound greater than the upper bound selects all nonzero values. VolumeMask::read selects finite nonzero values in the first frame.';
    example('mask',file+' '+lo+' '+hi);
  }
  c+='\nif (!mask) { DSET_delete(ds); return 1; }\nprintf("%d\\n", THD_countmask(DSET_NVOX(ds), mask));\nfree(mask);\nDSET_delete(ds);';
  snippets(c,rs,imports,'#include <stdlib.h>\n');
  drawSlices(k);
}

function trendChart(id,lines,cursor,lo,hi){
  const x=t=>10+940*t/(series.nt-1), y=v=>98-88*(v-lo)/(hi-lo);
  const grid=[0,10,20,30,39].map(j=>'<path d="M'+x(j)+' 0v108" stroke="#d8d9d1"/>').join('');
  const zero=lo<0&&hi>0?'<path d="M10 '+y(0)+'h940" stroke="#89928a"/>':'';
  const pin='<path d="M'+x(cursor)+' 0v108" stroke="#48504b" stroke-dasharray="3 3"/>';
  const paths=lines.map(([values,color])=>{
    const points=values.map((v,t)=>x(t)+','+y(v)).join(' ');
    return '<polyline fill="none" stroke="'+color+'" stroke-width="2.4" vector-effect="non-scaling-stroke" points="'+points+'"/><circle cx="'+x(cursor)+'" cy="'+y(values[cursor])+'" r="5" fill="'+color+'"/>';
  }).join('');
  $(id).innerHTML=grid+zero+pin+paths;
}
function renderDetrend(){
  const row=+$('row').value,i=+$('time').value,degree=+$('degree').value,drift=+$('drift').value;
  $('rowValue').textContent=row;$('timeValue').textContent=i;
  const input=series.rows[row].values.map((v,t)=>{
    const u=(t-20)/20;
    return v+drift*(6*u+8*u*u);
  });
  const residual=processing.residuals[row][4*drift+degree];
  const fit=input.map((v,j)=>v-residual[j]);
  const peak=Math.max(...processing.residuals[row].slice(drift*4,drift*4+4).flat().map(Math.abs));
  trendChart('fitPlot',[[input,'#1c6776'],[fit,'#c8421b']],i,Math.min(...input,...fit),Math.max(...input,...fit));
  trendChart('residualPlot',[[residual,'#1c6776']],i,-peak,peak);
  $('trendPoint').textContent=i*series.tr+' s · '+input[i].toFixed(3)+' − '+fit[i].toFixed(3)+' = '+residual[i].toFixed(3);
  $('residualPoint').textContent='Fixed scale across degrees · ±'+peak.toFixed(2);
  const rms=Math.sqrt(residual.reduce((sum,y)=>sum+y*y,0)/series.nt);
  facts([['Degree',degree],['Terms',degree+1],['Residual RMS',rms.toFixed(3)]]);
  $('detail').textContent='Row '+row+' · '+(drift?'Added drift 6u + 8u², u = (t − 20) / 20':'Original series')+' · t is the sample index';
  $('note').textContent='Each fit includes all lower degrees. Try linear and then quadratic with added drift. A higher degree can also remove part of the original signal. Both APIs modify a copy of the row in place. C uses float and Rust uses f64.';
  const file='surface/ts_groups.niml.dset';
  let [c,rs,imports]=openCode(file,true);
  c+='MRI_IMAGE *im = THD_extract_series('+row+', ds, 0);\nif (!im) { DSET_delete(ds); return 1; }\nfloat *y = MRI_FLOAT_PTR(im);\nint n = DSET_NVALS(ds);\n';
  rs+='let mut y = ds.dataset().time_series()?\n    .copy_series('+row+')?;\n';
  if(drift){
    c+='for (int t = 0; t < n; t++) {\n    float u = (t - 20) / 20.0f;\n    y[t] += 6*u + 8*u*u;\n}\n';
    rs+='for (t, value) in y.iter_mut().enumerate() {\n    let u = (t as f64 - 20.0) / 20.0;\n    *value += 6.0*u + 8.0*u*u;\n}\n';
  }
  c+=['THD_const_detrend(n, y, NULL);','THD_linear_detrend(n, y, NULL, NULL);','THD_quadratic_detrend(n, y, NULL, NULL, NULL);','THD_cubic_detrend(n, y);'][degree];
  c+='\nprintf("%.6f\\n", y['+i+']);\nmri_free(im);\nDSET_delete(ds);';
  rs+='Detrend::'+['Mean','Linear','Quadratic','Cubic'][degree]+'.apply(&mut y);\nprintln!("{:.6}", y['+i+']);';
  snippets(c,rs,'use afni_core::signal::Detrend;\n'+imports);
  example('detrend',"'"+dataPath+file+"' "+row+' '+degree+' '+drift);
}
renderLesson();
route();
