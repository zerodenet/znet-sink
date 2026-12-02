from pathlib import Path
p=Path('src-tauri/src/services/proxy_config.rs')
s=p.read_text()
a=s.index('pub(crate) async fn upsert_ordinary_subscription_runtime(')
b=s.index('fn ordinary_local_recovery_has_no_proxy_retarget',a)
part=s[a:b]
def at(marker, tag):
 global part
 part=part.replace(marker, '    eprintln!("PUB '+tag+' {}",tick.elapsed().as_micros()); let tick=std::time::Instant::now();\n'+marker,1)
part=part.replace('    let state = app_handle.state','    let tick=std::time::Instant::now();\n    let state = app_handle.state',1)
for marker,tag in [('    let previous =','lock'),('    let active =','build'),('    let options =','compose'),('    let capture =','validation'),('    let receipt =','journal'),('    let confirmed =','core_apply'),('    Ok((profile, Some(subscription)))','finish')]:at(marker,tag)
p.write_text(s[:a]+part+s[b:])
