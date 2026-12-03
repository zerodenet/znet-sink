// Exercise the real Rust build hook without rebuilding the GUI or invoking Node from it.
import {readFileSync,writeFileSync,mkdirSync,mkdtempSync,copyFileSync,rmSync,existsSync} from 'node:fs';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {tmpdir} from 'node:os';
import {execFileSync,spawnSync} from 'node:child_process';
import {sha256} from './license-common.mjs';
const root=fileURLToPath(new URL('../',import.meta.url)),work=mkdtempSync(join(tmpdir(),'znet-license-rust-hook-'));
try{
 // Resolve the same host build-dependency versions as the GUI. Cargo handles
 // transitive libraries and reports the executable independent of target layout.
 const host=/^host: ([A-Za-z0-9_.-]+)\r?$/m.exec(execFileSync('rustc',['-vV'],{encoding:'utf8'}))?.[1];
 if(!host)throw new Error('Rust compiler host identity missing');
 const metadata=JSON.parse(execFileSync('cargo',['metadata','--manifest-path',join(root,'src-tauri/Cargo.toml'),'--format-version','1','--locked','--offline','--filter-platform',host],{encoding:'utf8',maxBuffer:32*1024*1024}));
 const gui=metadata.packages.find(p=>p.name==='gui');
 const guiNode=metadata.resolve.nodes.find(n=>n.id===gui.id);
 const dependencies=['sha2','serde_json'].map(name=>{
  const dep=guiNode.deps.find(d=>d.name===name&&d.dep_kinds.some(k=>k.kind==='build'));
  const version=metadata.packages.find(p=>p.id===dep?.pkg)?.version;
  if(!version)throw new Error(`Build dependency identity missing: ${name}`);
  return `${name} = "=${version}"`;
 });
 const target='license-hook-probe';
 writeFileSync(join(work,'Cargo.toml'), `[package]\nname = "${target}"\nversion = "0.0.0"\nedition = "2021"\n[dependencies]\n${dependencies.join('\n')}\n`);
 mkdirSync(join(work,'src'));
 writeFileSync(join(work,'src/main.rs'),`#[path=${JSON.stringify(join(root,'src-tauri/build_license_inventory.rs'))}] mod hook;fn main(){hook::emit(&["tool-dns"]);}`);
 copyFileSync(join(root,'src-tauri/Cargo.lock'),join(work,'Cargo.lock'));
 // Prune the copied lockfile to this standalone probe before the locked build.
 execFileSync('cargo',['metadata','--offline','--format-version','1','--filter-platform',host],{cwd:work,stdio:['ignore','ignore','inherit']});
 const output=execFileSync('cargo',['build','--offline','--locked','--message-format=json-render-diagnostics'],{cwd:work,encoding:'utf8'});
 const probes=output.trim().split('\n').map(line=>JSON.parse(line)).filter(m=>
  m.reason==='compiler-artifact'&&m.target.name===target&&m.target.kind.includes('bin')&&m.executable);
 if(probes.length!==1)throw new Error('Expected exactly one Cargo license probe executable');
 const binary=probes[0].executable;
 const out=join(work,'out');mkdirSync(out);
 const text='Actual license terms',hash=sha256(text),prepared={schemaVersion:1,target:{triple:'aarch64-linux-android',profile:'release',features:['tool-dns']},provenance:{inputs:['Cargo.toml','Cargo.lock'].map(name=>({label:`src-tauri/${name}`,sha256:sha256(readFileSync(join(root,'src-tauri',name)))}))},entries:[],texts:[{id:`sha256-${hash}`,sha256:hash,text}],gaps:[]};
 for(const label of ['LICENSE','src-tauri/crates/client-capabilities/Cargo.toml'])prepared.provenance.inputs.push({label,sha256:sha256(readFileSync(join(root,label)))});
 const materialLabel='resources/licenses/rust-package-materials.json';
 if(existsSync(join(root,materialLabel)))prepared.provenance.inputs.push({label:materialLabel,sha256:sha256(readFileSync(join(root,materialLabel)))});
 const input=join(work,'inventory.json');
 const run=(value,extra={})=>{
  if(value)writeFileSync(input,JSON.stringify(value));
  const env={...process.env,TARGET:'aarch64-linux-android',PROFILE:'release',OUT_DIR:out,ZNET_LICENSE_INVENTORY:input,ZNET_REQUIRE_LICENSE_INVENTORY:'1'};
  delete env.TAURI_ZNET_LICENSE_INVENTORY;delete env.TAURI_ZNET_REQUIRE_LICENSE_INVENTORY;
  for(const [key,value]of Object.entries(extra)){if(value===null)delete env[key];else env[key]=value;}
  return spawnSync(binary,[],{cwd:join(root,'src-tauri'),env,encoding:'utf8'});
 };
 if(run(prepared).status!==0)throw new Error('Valid target inventory rejected');
 const reject=value=>{if(run(value).status===0)throw new Error('Invalid release inventory accepted');};
 reject({...prepared,target:{...prepared.target,triple:'aarch64-apple-ios'}});
 reject({...prepared,target:{...prepared.target,features:[]}});
 reject({...prepared,provenance:{inputs:prepared.provenance.inputs.map(i=>({...i,sha256:'0'.repeat(64)}))}});
 for(const label of ['LICENSE','src-tauri/crates/client-capabilities/Cargo.toml'])reject({...prepared,provenance:{inputs:prepared.provenance.inputs.map(i=>i.label===label?{...i,sha256:'0'.repeat(64)}:i)}});
 reject({...prepared,provenance:{inputs:[...prepared.provenance.inputs,{label:'src-tauri/crates/../Cargo.toml',sha256:'0'.repeat(64)}]}});
 if(existsSync(join(root,materialLabel))){
  reject({...prepared,provenance:{inputs:prepared.provenance.inputs.filter(i=>i.label!==materialLabel)}});
  reject({...prepared,provenance:{inputs:prepared.provenance.inputs.map(i=>i.label===materialLabel?{...i,sha256:'0'.repeat(64)}:i)}});
 }
 reject({...prepared,texts:[{...prepared.texts[0],text:'tampered'}]});
 reject({...prepared,entries:[{id:'row',licenseTextIds:['absent'],noticeTextIds:[]}]});
 const debug=run(prepared,{PROFILE:'debug',ZNET_REQUIRE_LICENSE_INVENTORY:'0'});if(debug.status!==0)throw new Error('Optional debug initialization must remain available');
 const stub=JSON.parse(readFileSync(join(out,'license-inventory.rust.json'),'utf8'));if(stub.provenance.kind!=='inventory-unavailable'||stub.entries.length!==0)throw new Error('Debug mismatch falsely claims inventory available');
 const ios={...prepared,target:{...prepared.target,triple:'aarch64-apple-ios-sim',profile:'debug'}};
 const forwarded={TARGET:'aarch64-apple-ios-sim',PROFILE:'debug',ZNET_LICENSE_INVENTORY:null,ZNET_REQUIRE_LICENSE_INVENTORY:null,TAURI_ZNET_LICENSE_INVENTORY:input,TAURI_ZNET_REQUIRE_LICENSE_INVENTORY:'1'};
 if(run(ios,forwarded).status!==0)throw new Error('CLI-forwarded required iOS debug inventory rejected');
 const actual=JSON.parse(readFileSync(join(out,'license-inventory.rust.json'),'utf8'));
 if(actual.target.triple!==ios.target.triple||actual.target.profile!==ios.target.profile
  ||JSON.stringify(actual.target.features)!==JSON.stringify(ios.target.features)
  ||actual.provenance.kind==='inventory-unavailable')throw new Error('Forwarded iOS debug inventory not embedded');
 for(const extra of [
  {...forwarded,TAURI_ZNET_LICENSE_INVENTORY:null},
  {...forwarded,ZNET_LICENSE_INVENTORY:input+'-conflict'},
  {...forwarded,ZNET_REQUIRE_LICENSE_INVENTORY:'0'},
 ])if(run(ios,extra).status===0)throw new Error('Required debug inventory accepted missing/conflicting CLI inputs');
 if(run(prepared,{PROFILE:'debug'}).status===0)throw new Error('Required debug inventory accepted a profile mismatch');
 console.log('Rust license build hook: direct/CLI-forwarded required debug and release, conflict/missing/target/features/input SHA/text tamper rejection, optional debug stub passed');
}finally{rmSync(work,{recursive:true,force:true});}
