'use strict';
const $=id=>document.getElementById(id);
const all=selector=>[...document.querySelectorAll(selector)];
const escapeText=text=>text.replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;');
const pressed=(buttons,index)=>buttons.forEach((b,i)=>b.setAttribute('aria-pressed',i===index));
function code(id,source){
  const parts=source.split(/(\/\/[^\n]*|"[^"]*"|\b(?:THD_\w+|DSET_\w+|MRI_\w+|DatasetReader|DatasetReadOptions|use|let|mut|int|float|if|return|for|in|Some|None|\w+(?=\())\b)/g);
  $(id).innerHTML=parts.map((p,i)=>{
    if(!(i%2))return escapeText(p);
    const cls=p.startsWith('//')?'cm':p.startsWith('"')?'str':/^(use|let|mut|if|return|for|in|float|int)$/.test(p)?'kw':'fn';
    return '<span class="'+cls+'">'+escapeText(p)+'</span>';
  }).join('');
}
const lessons=[
 ['One reader, four formats.','Switch between a volume and a surface dataset. The file changes, but the same calls give you the number of sub-bricks and stored rows.'],
 ['Follow the sub-brick.','A selector changes logical order. Pick a source order, then choose a logical brick below the code to see where its values came from.'],
 ['From threshold to q.','Follow the curves in fdr+orig.HEAD[1,0,1]. Change the threshold and compare the repeated F-statistic to the T-statistic between them.'],
 ['Read across time.','Pick a row of ts_groups.niml.dset. Move the time index to follow one node across all 40 time points. The repetition time is 2 seconds.'],
 ['Compare two nodes.','Hold the seed at row 5 and change the second row. Rows 0–20 share one signal and 21–41 share another. Compare Pearson’s linear correlation with Spearman’s rank correlation.'],
 ['From t to p and back.','Change the degrees of freedom and the t statistic. Compare the two-sided p-value with 0.01, then check the critical t for that probability.'],
 ['Build a voxel mask.','Select nonzero values inside an inclusive intensity range. Inspect the bright island at the upper left of slice 12, then compare with automasking.'],
 ['Let AFNI find the mask.','Change the clip fraction and switch between a single threshold and a spatially varying one. Watch what happens to the isolated island and the two dark pockets on slice 12.'],
 ['Remove a trend.','Fit a polynomial to one node’s 40 time points. Switch between the original signal and a copy with known drift. The residual is the input minus the fitted trend.'],
 ['Attach data to a mesh.','Open ico_ascii.gii for the geometry, then choose a NIML or GIfTI dataset for the values. Compare vertices 8 and 7 in a sparse file. Switch to dense data to see how their rows change.'],
 ['Map between surface states.','The spec file declares ico.asc as the local domain parent of ico_mirror.asc. Follow a value by vertex ID across both surfaces and compare it with a nearest-coordinate lookup.'],
 ['Search the vertices.','Choose a seed and follow triangle edges by ring or distance. Switch to Nearest XYZ to find the vertex closest to a point in space.'],
 ['MapIcosahedron','Resample 151,390 native left-hemisphere vertices onto a standard mesh. Follow one target through the registered sphere. Switch from thickness to parcellation to compare weighted interpolation with nearest neighbor.'],
 ['One voxel, three coordinate systems.','Drag the crosshair in any slice or enter a DICOM or RAS point to find its voxel. Choose Sample IJK to compare nearest neighbor and trilinear interpolation between voxel centers.'],
 ['Cardinal axes and obliquity.','Start with a cardinal grid. Apply +18° and follow one voxel through AFNI, FSL and NiPy. The voxel values stay in the same order. Which coordinates change?']
];
let step=0,iv=0;
const steps=all('[data-step]');
for(const [index,item] of fixtures.entries())$('file').add(new Option(item.path.split('/')[1],index));
function selectors(){
  const last=fixtures[$('file').value].bricks.length-1;
  const options=last?['['+last+',0]','[1,0,1]','[0..$]','[$]']:['[0]','[0,0]'];
  $('selector').replaceChildren(...options.map(s=>new Option(s,s)));
}
selectors();
function snippets(c,rust,imports,headers=''){
  const indent=s=>s.split('\n').map(line=>line?'    '+line:'').join('\n');
  code('c','#include "mrilib.h"\n#include <stdio.h>\n'+headers+'\nint main(void) {\n'+indent(c)+'\n    return 0;\n}');
  code('rust',imports+'\nuse std::error::Error;\n\nfn main() -> Result<(), Box<dyn Error>> {\n'+indent(rust)+'\n    Ok(())\n}');
}
function example(name,args){
  $('rustSource').href='examples/'+name+'.rs';
  $('cSource').href='examples/'+name+'.c';
  $('command').textContent='cargo run --example '+name+' -- '+args;
}
function facts(items){
  $('facts').innerHTML=items.map(([key,num])=>'<div><small>'+key+'</small><b>'+num+'</b></div>').join('');
}
const dataPath='../crates/afni-io/tests/data/';
function openCode(file,sparse){
  const cut=file.lastIndexOf('/')+1;
  const name=JSON.stringify((file.startsWith('fixtures/')?'':dataPath)+file.slice(0,cut));
  file=file.slice(cut);
  const c='char name[] = '+name+'\n    "'+file+'";\nTHD_3dim_dataset *ds = THD_open_dataset(name);\nif (!ISVALID_DSET(ds)) return 1;\nDSET_load(ds);\nif (!DSET_LOADED(ds)) { DSET_delete(ds); return 1; }\n';
  const rs='let name = concat!(\n    '+name+',\n    "'+file+'");\n'+(sparse?'let opts = DatasetReadOptions { node_count: Some(42) };\nlet ds = DatasetReader::open_with_options(name, opts)?\n    .load()?;':'let ds = DatasetReader::open(name)?.load()?;')+'\n';
  return [c,rs,sparse?'use afni_io::dset::{DatasetReadOptions, DatasetReader};':'use afni_io::dset::DatasetReader;'];
}
function renderLesson(){
  $('lessonTitle').textContent=lessons[step][0];$('lessonText').textContent=lessons[step][1];
  $('chapterLabel').textContent='Lesson '+String(step+1).padStart(2,'0')+' / '+lessons.length;
  pressed(steps,step);
  $('file').parentNode.hidden=step>=2;
  const temporal=step===3||step===4;
  const mask=step===6,auto=step===7,detrend=step===8;
  const range=mask&&$('maskRule').value==='range';
  $('slices').hidden=!(mask||auto);
  $('trend').hidden=!detrend;
  for(const [key,show] of Object.entries({maskInput:mask||auto,selector:step===1,threshold:step===2,row:temporal||detrend,time:temporal||detrend,slice:mask||auto,maskRule:mask,minimum:range,maximum:range,clip:auto,gradual:auto,degree:detrend,drift:detrend,df:step===5,stat:step===5})){
    $(key+'Group').hidden=!show;
  }
  $('trace').hidden=!temporal;
  $('bricks').hidden=step>2;
  $('next').textContent=step===lessons.length-1?'Browse THD calls →':'Next lesson →';
  surfaceControls(step>=12?-1:step);
  $('coordLab').hidden=step!==13;
  $('obliqueLab').hidden=step!==14;
  $('controls').hidden=step>=13;
  const subjects=step===12&&location.hash==='#lesson-13-subjects';
  const roi=step===12&&(location.hash==='#lesson-13-roi'||isDatasetLesson());
  $('roiLab').hidden=!roi;
  $('icoRoi').setAttribute('aria-current',String(roi));
  $('subjectLab').hidden=!subjects;
  $('icoSwitch').hidden=step!==12;
  $('icoSubjects').setAttribute('aria-current',String(subjects));
  for(const key of ['icoDepthGroup','icoTargetGroup','icoShapeGroup','icoDisplayGroup','icoLesson','icoExplain'])$(key).hidden=step!==12||subjects||roi;
  if(roi)return renderRoi();
  if(subjects)return renderSubjects();
  if(step===12)return renderIcosahedron();
  if(step===13)return renderCoordinates();
  if(step===14)return renderObliquity();
  if(step>=9)return renderSurface();
  if(mask||auto)return renderMask(auto);
  if(detrend)return renderDetrend();
  if(temporal)return renderSeries();
  if(step===5)return renderTest();
  const item=fixtures[$('file').value],fdr=step===2,sparse=!fdr&&item.path.includes('sparse');
  const selector=step===1?$('selector').value:'';
  const file=fdr?'volume/fdr+orig.HEAD[1,0,1]':item.path+selector;
  const last=item.bricks.length-1;
  if(step===1&&!last)$('lessonText').textContent='The anatomy has one frame. Choose [0,0] to read that same frame twice, or pick a time series to reorder different frames.';
  const ids=fdr?[1,0,1]:selector==='[$]'||selector==='[0]'?[last]:!selector||selector==='[0..$]'?item.bricks.map((_,i)=>i):selector==='[1,0,1]'?[1,0,1]:[last,0];
  const t=Number($('threshold').value),thr=(t/10).toFixed(1);
  $('thresholdValue').textContent=thr;
  let [c,rs,imports]=openCode(file,sparse);
  if(step===0){
    c+='printf("%d x %d\\n", DSET_NVALS(ds), DSET_NVOX(ds));';
    rs+='println!("{} x {}", ds.nvals(), ds.nvox());';
  }else if(step===1){
    c+='MRI_IMAGE *im = THD_extract_float_brick('+iv+', ds);\nif (!im) { DSET_delete(ds); return 1; }\nprintf("%f\\n", MRI_FLOAT_PTR(im)[0]);\nmri_free(im);';
    rs+='let brick = ds.extract_float_brick('+iv+')?;\nprintln!("{}", brick[0]);';
  }else{
    c+='float z = THD_fdrcurve_zval(ds, '+iv+', '+thr+'f);\ndouble q = z > 0 ? 2.0 * qg(z) : 1.0;\nprintf("%.8f\\n", q);';
    rs+='let col = ds.dataset().column_at('+iv+')?;\nlet q = col.q_for_threshold('+thr+').transpose()?;\nif let Some(q) = q { println!("{}", q.get()); }';
  }
  snippets(c+'\nDSET_delete(ds);',rs,imports);
  facts(fdr?[['Threshold',thr],['Source',ids[iv]],['q-value',curves[iv].q[t].toPrecision(5)]]:[['NVALS',ids.length],['NVOX',item.ids?.length??item.size],[item.path.startsWith('surface/')?'Nodes':'Voxels',item.size]]);
  $('bricks').replaceChildren(...ids.map((index,i)=>{
    const btn=document.createElement('button');
    btn.textContent='['+i+'] '+(fdr?curves[i].label:item.bricks[index].label);
    btn.setAttribute('aria-pressed',i===iv);
    btn.onclick=()=>{iv=i;renderLesson();$('bricks').children[i].focus({preventScroll:true})};
    return btn;
  }));
  $('detail').textContent=fdr?'Source ['+ids[iv]+']  ·  q = '+curves[iv].q[t].toPrecision(6):
    'Source ['+ids[iv]+']  ·  First values  '+item.bricks[ids[iv]].values.slice(0,4).join('   ');
  $('note').textContent=fdr?'C returns z(q) and needs a conversion. Rust returns a q-value directly. The first and last bricks must give the same result.':
    item.path==='fixtures/tilt.nii.gz'?'This NIfTI has no sub-brick label. The C reader displays ? and Rust generates a label by output position. Both read the same frame.':
    step===1?'The selector applies before extraction. Logical index 0 reads source index '+ids[0]+'. Both examples return scaled values.':
    sparse?'Only 11 rows are stored on a 42-node surface. Pass the full node count when opening sparse files.':
    'VolumeReader reads frames on demand. The surface reader decodes the document when it opens. Both expose a shared Dataset after load().';
  example(fdr?'fdr':'dataset',"'"+(file.startsWith('fixtures/')?'':dataPath)+file+"'"+(fdr?' '+thr:sparse?' 42':''));
}
function renderSeries(){
  const row=Number($('row').value),i=Number($('time').value),corr=step===4;
  const seed=series.rows[5],other=series.rows[row],a=seed.values,b=other.values;
  $('timeValue').textContent=i;$('rowValue').textContent=row;
  $('traceTitle').innerHTML=(corr?'<b>Seed 5</b> &nbsp; / &nbsp; ':'')+'Row '+row;
  $('tracePoint').textContent=i*series.tr+' s  ·  '+(corr?a[i].toFixed(3)+' / ':'')+b[i].toFixed(3);
  const lo=Math.min(...b,...(corr?a:[])),hi=Math.max(...b,...(corr?a:[]));
  const x=j=>10+940*j/(series.nt-1),y=v=>109-98*(v-lo)/(hi-lo||1);
  function line(values,color){
    return '<polyline fill="none" stroke="'+color+'" stroke-width="2.5" vector-effect="non-scaling-stroke" points="'+values.map((v,j)=>x(j)+','+y(v)).join(' ')+'"/><circle cx="'+x(i)+'" cy="'+y(values[i])+'" r="5" fill="'+color+'"/>';
  }
  $('plotLines').innerHTML=[0,10,20,30,39].map(j=>'<path d="M'+x(j)+' 0v120" stroke="#d8d9d1"/>').join('')+
    '<path d="M'+x(i)+' 0v120" stroke="#484d47" stroke-dasharray="3 3"/>'+(corr?line(a,'#1c6776'):'')+line(b,'#c8421b');
  const file='surface/ts_groups.niml.dset';
  let [c,rs,imports]=openCode(file,true);
  rs+='let time = ds.dataset().time_series()?;\n';
  if(corr){
    c+='float y[40];\nMRI_IMAGE *seed = THD_extract_series(5, ds, 0);\nif (!seed || DSET_NVALS(ds) != 40 ||\n    THD_extract_array('+row+', ds, 0, y) != 0) {\n    if (seed) mri_free(seed);\n    DSET_delete(ds); return 1;\n}\nfloat *x = MRI_FLOAT_PTR(seed);\nfloat r = THD_pearson_corr(40, x, y);\nfloat rho = THD_spearman_corr_nd(40, x, y);\nprintf("%f %f\\n", r, rho);\nmri_free(seed);';
    imports+='\nuse afni_core::correlation::{pearson, spearman};';
    rs+='let x = time.copy_series(5)?;\nlet y = time.copy_series('+row+')?;\nlet r = pearson(&x, &y)?;\nlet rho = spearman(&x, &y)?;\nprintln!("{r} {rho}");';
    facts([['Seed',5],['Pearson r',other.r.toFixed(4)],['Spearman ρ',other.rho.toFixed(4)]]);
    $('detail').textContent='Rows 5 and '+row+' · '+series.nt+' paired values';
    $('note').textContent='Pearson compares the original values. Spearman compares ranks. THD_spearman_corr_nd preserves both arrays, as Rust does with borrowed slices. Moving the time cursor leaves the full correlation unchanged.';
  }else{
    c+='MRI_IMAGE *im = THD_extract_series('+row+', ds, 0);\nif (!im) { DSET_delete(ds); return 1; }\nprintf("%d %f\\n", DSET_NVALS(ds), MRI_FLOAT_PTR(im)['+i+']);\nmri_free(im);';
    imports+='\nuse afni_core::instacorr::prepare_dataset;';
    rs+='let values = time.copy_series('+row+')?;\nlet prepared = prepare_dataset(ds.dataset(),\n    &Default::default())?;\nlet nt = prepared.time_point_count();\nprintln!("{nt} {}", values['+i+']);';
    facts([['Rows',series.rows.length],['Time points',series.nt],['TR',series.tr+' s']]);
    $('detail').textContent='Node '+other.node+' · Index '+i+' · Value '+b[i].toFixed(5);
    $('note').textContent='THD_extract_series(..., 0) requests scaled data. Rust reads the original row through time_series(). Preparation keeps the same temporal length. DSET_NVALS equals the time count here because all 40 bricks are time points.';
  }
  snippets(c+'\nDSET_delete(ds);',rs,imports);
  example('series',"'"+dataPath+file+"' "+row);
}
function renderTest(){
  const df=Number($('df').value),idx=Number($('stat').value),t=(idx/10).toFixed(1);
  const {cutoff,p}=testsByDf[df];
  $('statValue').textContent=t;
  snippets('float aux[] = {'+df+'.0f};\nfloat p = THD_stat_to_pval('+t+'f, FUNC_TT_TYPE, aux);\nfloat cutoff = THD_pval_to_stat(0.01f,\n    FUNC_TT_TYPE, aux);\nprintf("%.10g %f\\n", p, cutoff);',
    'let spec = StatSpec::new(StatKind::Ttest, &['+df+'.0], 0.0);\nlet tail = Tail::TwoSided;\nlet p = p_value(&spec, '+t+', tail)?.p();\nlet cutoff = critical_value(&spec, 0.01, tail)?;\nprintln!("{p} {cutoff}");',
    'use afni_core::stat::{StatKind, StatSpec};\nuse afni_core::stats::{critical_value, p_value, Tail};');
  facts([['t',t],['p',p[idx].toPrecision(5)],['Critical t',cutoff.toFixed(4)]]);
  $('detail').textContent='df = '+df+' · p '+(p[idx]<.01?'<':'≥')+' 0.01';
  $('note').textContent='FUNC_TT_TYPE uses a two-sided test. Rust makes that choice explicit with Tail::TwoSided. This p-value describes one test. Lesson 3 uses a stored FDR curve to look up q.';
  example('ttest',df+' '+t);
}
function lesson(index){step=index;iv=0;renderLesson()}
steps.forEach((b,i)=>b.onclick=()=>{location.hash='lesson-'+(i+1)});
$('file').onchange=()=>{selectors();lesson(step)};
$('selector').onchange=()=>lesson(step);
for(const id of ['threshold','time','row','df','stat','slice','maskRule','clip','gradual','degree','drift'])$(id).oninput=renderLesson;
$('next').onclick=()=>{location.hash=step===lessons.length-1?'thd':'lesson-'+(step+2)};
all('[data-copy]').forEach(b=>b.onclick=async()=>{
  const block=$(b.dataset.copy);
  try{await navigator.clipboard.writeText(block.textContent);b.textContent='Copied'}
  catch{const r=document.createRange();r.selectNodeContents(block);getSelection().removeAllRanges();getSelection().addRange(r);b.textContent='Selected'}
  setTimeout(()=>b.textContent='Copy',1600);
});

const modes=all('#modes button'),byPath=new Map(symbols.map(row=>[row[0],row]));
const reviewed=thd.filter(row=>row[3]);
let mode=0,limit=35;
function modules(){
  const values=new Set(symbols.filter(([name])=>name.startsWith($('crate').value.replace('-','_'))).map(([name])=>name.split('::')[1]));
  $('module').replaceChildren(new Option('All modules',''),...[...values].sort().map(v=>new Option(v,v)));
}
function families(){
  const old=$('family').value,scope=$('coverage').value;
  const files=new Set(thd.filter(r=>scope==='all'||!!r[3]===(scope==='mapped')).map(r=>r[1]));
  $('family').replaceChildren(new Option('All source files',''),...[...files].sort().map(f=>new Option(f,f)));
  if(files.has(old))$('family').value=old;
}
function tag(name,text,cls){
  const el=document.createElement(name);el.textContent=text;if(cls)el.className=cls;return el;
}
function entry(left,right,sig,desc){
  const el=document.createElement('details'),title=document.createElement('summary');
  title.append(tag('code',left),tag('code',right));el.append(title);
  el.append(tag('p',desc||'See the declaration below.'),tag('pre',sig));
  return el;
}
function thdEntry([name,file,line,path,kind,note,jump]){
  const location=file+':'+line;
  if(!path){
    const row=tag('div','','location source');
    row.append(tag('code',name),tag('code',location+' · Source only'));
    return row;
  }
  const [,,sig,desc]=byPath.get(path);
  const el=entry(name,path,sig,note);
  const meta=tag('div',location,'meta');meta.append(tag('span',kind,'kind'));
  el.querySelector('summary').after(meta);
  if(desc)el.append(tag('p',desc));
  if(jump){
    const link=tag('a','Try lesson '+String(jump).padStart(2,'0')+' · '+lessons[jump-1][0]+' →','jump');
    const method=jump===13&&path.includes('::nearest_')?'labels':name==='SUMA_morphToStd'?'pair':jump===12?(name==='SUMA_Search_Min_Dist'?'xyz':
      ['SUMA_getoffsets2','SUMA_SurfaceMetrics_eng','SUMA_Make_Edge_List_eng'].includes(name)?'mm':'rings'):null;
    link.href='#lesson-'+jump+(method?'-'+method:'');el.append(link);
  }
  return el;
}
function results(){
  const q=$('query').value.trim().toLowerCase(),crate=$('crate').value.replace('-','_'),module=$('module').value;
  const isTHD=mode===0,isSUMA=mode===3;
  for(const key of ['crate','module'])$(key).hidden=isTHD||isSUMA;
  for(const key of ['coverage','family'])$(key).hidden=!isTHD;
  $('apiIntro').textContent=isSUMA?'SUMA surface calls and their Rust workflows. Expand an entry to see the source location, Rust declaration and interactive example.':isTHD?reviewed.length+' reviewed Rust mappings across '+thd.length.toLocaleString('en-US')+' THD functions in AFNI '+thdRevision+'. Expand a mapping for its C source location and Rust signature. Source only means the mapping is still unreviewed.':
    mode===1?'Search C aliases attached to Rust declarations. For additional workflows and C file locations, choose THD functions.':'Search the public Rust API by crate, module, method or C alias.';
  $('query').placeholder=isSUMA?'Try SUMA_LoadDset_s, vertex or rings':isTHD?'Try THD_extract_series, mask or thd_correlate.c':'Try DatasetReader, nvox or pearson';
  const scope=$('coverage').value,family=$('family').value;
  const matches=isSUMA?surfaceLab.api.filter(row=>!q||(row[4]===13&&'mapicosahedron'.includes(q))||row.join(' ').toLowerCase().includes(q)).map(([name,file,line,path,jump,note])=>[name,file,line,path,'Workflow',note,jump]):isTHD?thd.filter(([name,file,,path])=>
    (scope==='all'||!!path===(scope==='mapped'))&&(!family||file===family)&&
    (!q||[name,file,path].some(s=>s.toLowerCase().includes(q)))):
    symbols.filter(([name,c])=>name.startsWith(crate)&&(!module||name.split('::')[1]===module)&&
    (mode===2||c.length)&&(!q||[name,...c].some(s=>s.toLowerCase().includes(q))));
  const exact=r=>((isTHD||isSUMA)?[r[0]]:[r[0],...r[1]]).some(s=>s.toLowerCase()===q);
  if(q)matches.sort((a,b)=>Number(exact(b))-Number(exact(a)));
  pressed(modes,mode);
  $('count').textContent=matches.length+(matches.length===1?' entry':' entries');
  $('results').replaceChildren(...matches.slice(0,limit).map(row=>{
    if(isTHD||isSUMA)return thdEntry(row);
    const [name,c,sig,desc]=row;
    const item=entry(c.join(' / ')||name.split('::').slice(0,2).join('::'),name,sig,desc);
    if(name.startsWith('afni_core::sampling::')){
      const link=tag('a','Try lesson 14 · Sample IJK →','jump');
      link.href='#lesson-14-sample';
      item.append(link);
    }
    return item;
  }));
  if(!matches.length){
    $('results').textContent='No matches in these filters. ';
    const reset=tag('button',isTHD?'Search all THD sources':'Search all Rust entries','jump');
    reset.onclick=()=>{if(isTHD){$('coverage').value='all';$('family').value='';families()}else{mode=2;$('crate').value='';modules()}filter()};
    $('results').append(reset);
  }
  $('more').hidden=matches.length<=limit;
}
function filter(){limit=35;results()}
$('query').oninput=()=>{
  const q=$('query').value.trim();
  if(/^(SUMA_|MapIco)/i.test(q))mode=3;
  else if(/^THD_/i.test(q)&&q.toUpperCase()!=='THD_3DIM_DATASET'){
    if(mode!==0){mode=0;$('family').value=''}
    if($('coverage').value==='mapped'&&!reviewed.some(r=>r[0].toLowerCase().includes(q.toLowerCase()))){
      $('coverage').value='all';families();
    }
  }else if(/^(DSET_|THD_3dim_dataset|GA_)/i.test(q))mode=1;
  else if(mode===0&&q&&!thd.some(r=>[r[0],r[1],r[3]].some(s=>s.toLowerCase().includes(q.toLowerCase()))))mode=2;
  filter();
};
$('crate').onchange=()=>{modules();filter()};$('module').onchange=filter;
$('coverage').onchange=()=>{families();filter()};$('family').onchange=filter;
modes.forEach((b,i)=>b.onclick=()=>{mode=i;filter()});
$('more').onclick=()=>{limit+=35;results()};
modules();families();results();

const questions=[
 ['Stored rows','DSET_NVOX counts 11 rows on a sparse 42-node surface. The shared method keeps the C spelling. The core Dataset exposes row_count().','nvox()','row_count()','let n = ds.'],
 ['Loading a dataset','The loaded value retains file metadata. The core Dataset is accessible through dataset(). LoadedDataset makes that state explicit.','LoadedDataset','AfniDataset','let ds: ',' = reader.load()?;'],
 ['Column statistics','BRICK_STATS holds min and max, while BRICK_STATSYM describes a test. The spec suffix identifies the decoded test and its parameters.','brick_stat_spec(iv)','brick_stat(iv)','let test = ds.'],
 ['Reading scaled data','The AFNI name explains the output type. The volume reader already uses frame(). Keep the explicit conversion on the shared dataset.','extract_float_brick(iv)','frame(iv)','let data = ds.','?;'],
 ['Time points','Domain::sample_count() counts spatial positions. PreparedSeries::time_point_count() counts time points per series. The old spelling is deprecated.','time_point_count()','sample_count()','let nt = prepared.'],
 ['The starting call','DatasetReader::open is the new shared entry point. Search THD_open_dataset to find this method.','DatasetReader::open(name)','open_dataset(name)','let reader = ','?;']
];
const storageKey='afni-naming-v1';
let votes={};
try{votes=JSON.parse(localStorage.getItem(storageKey))||{}}catch{}
function save(){
  let status=questions.filter(([title])=>votes[title]?.choice).length+' of '+questions.length+' local reviews · 6 adopted';
  try{localStorage.setItem(storageKey,JSON.stringify(votes))}
  catch{status+=' · session only'}
  $('progress').textContent=status;
}
questions.forEach(([title,why,a,b,prefix,suffix=';'],idx)=>{
  const div=document.createElement('section');div.className='reviewItem';
  div.innerHTML='<div><div class="kicker">Adopted 0'+(idx+1)+' · '+a+'</div><h3>'+title+'</h3><p>'+why+'</p></div><div><pre></pre><div class="choices"></div><textarea rows="2" placeholder="Suggest another name or leave a note" aria-label="Notes for '+title+'"></textarea></div>';
  const opts=[a,b,'Undecided'],record=votes[title]??={};
  const preview=div.querySelector('pre'),choices=div.querySelector('.choices'),text=div.querySelector('textarea');
  function update(){
    const current=record.choice===b?b:a;
    const type=['afni_io::dset::LoadedDataset','afni_io::dset::'+current,'afni_io::dset::LoadedDataset','afni_io::dset::LoadedDataset','afni_core::instacorr::PreparedSeries','afni_io::dset::'+(current===a?'DatasetReader':'open_dataset')][idx];
    const note=current===a?'':'// Alternative spelling for discussion\n';
    preview.textContent=note+'use '+type+';\n\n'+prefix+current+suffix;
    pressed([...choices.children],opts.indexOf(record.choice));
  }
  opts.forEach(s=>{
    const btn=document.createElement('button');btn.textContent=s;
    btn.onclick=()=>{record.choice=s;update();save()};choices.append(btn);
  });
  text.value=record.note||'';text.oninput=()=>{record.note=text.value;save()};
  update();$('decisions').append(div);
});
save();
$('export').onclick=()=>{
  const content='# AFNI naming review\n\n'+questions.map(([title,why,a,b])=>{
    const r=votes[title];return '## '+title+'\n\n'+why+'\n\nAdopted `'+a+'` · Alternative `'+b+'`\n\nLocal choice — '+(r.choice||'Unreviewed')+'\n\n'+(r.note||'');
  }).join('\n\n');
  const a=document.createElement('a');a.href=URL.createObjectURL(new Blob([content],{type:'text/markdown'}));a.download='afni-naming-review.md';a.click();setTimeout(()=>URL.revokeObjectURL(a.href),1000);
};
// This deep link targets a section below panels whose heights change on load.
function isDatasetLesson(){return ['#lesson-13-functional','#lesson-13-parcels'].includes(location.hash)}
if(isDatasetLesson())history.scrollRestoration='manual';
function route(){
  const id=location.hash.slice(1),page=['thd','suma'].includes(id)?'api':['api','review'].includes(id)?id:'guide';
  if(id==='suma'){mode=3;$('query').value='';filter()}
  if(id==='thd'){
    mode=0;$('coverage').value='mapped';$('family').value='';$('query').value='';families();filter();
  }
  const selected=/^lesson-([1-9]\d*)(?:-(rings|mm|xyz|labels|pair|subjects|roi|functional|parcels|sample|deoblique))?$/.exec(id);
  if(selected&&Number(selected[1])>lessons.length){location.hash='guide';return}
  if(selected?.[1]==='13'){
    if(selected[2]==='labels')renderIcosahedron.parcelExample();
    else if(selected[2]!=='pair')$('icoDisplay').value='0';
  }
  if(selected?.[1]==='12'&&['rings','mm','xyz'].includes(selected[2])){
    $('method').value=selected[2];
    if(selected[2]==='xyz')$('domain').value='ico';
    else {
      $('corticalMethod').value=selected[2];
      $('corticalLimit').value=selected[2]==='mm'?6:4;
    }
  }
  if(selected||id==='lesson')lesson(selected?Number(selected[1])-1:0);
  all('main').forEach(el=>el.hidden=el.id!==page);
  all('nav a').forEach(a=>{if(a.hash==='#'+page)a.setAttribute('aria-current','page');else a.removeAttribute('aria-current')});
  if(isDatasetLesson())$('func141').scrollIntoView();
  else if(selected||id==='lesson')$('lesson').scrollIntoView();else scrollTo(0,0);
}
function search(){mode=2;$('crate').value='';modules();filter();location.hash='api';route();$('query').focus();$('query').select()}
$('searchGo').onclick=search;
window.addEventListener('keydown',e=>{if((e.metaKey||e.ctrlKey)&&e.key.toLowerCase()==='k'){e.preventDefault();search()}});
window.addEventListener('hashchange',route);
