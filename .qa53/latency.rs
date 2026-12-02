#[cfg(target_os = "linux")]
#[test]
#[ignore = "isolated Linux benchmark with a released Zero and Xvfb"]
fn real_manual_subscription_latency() {
    use crate::{models::{app_config::AppConfig,proxy_config::ProxyConfigProfile,subscription::SubscriptionProfile},services::{app_config_store,app_database,domain_store},state::app_state::AppState};
    use tauri::Manager;
    use base64::Engine;
    use std::{io::{BufRead,BufReader,Write},sync::{Arc,atomic::{AtomicUsize,Ordering}}};
    let dir=tempfile::tempdir().unwrap();
    std::env::set_var("ZNET_SINK_DATA_DIR",dir.path());
    let (mut core,ep)=spawn(dir.path());wait_for_ready(&mut core.0,&ep).unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();
    let origin=format!("http://{}",listener.local_addr().unwrap()); let url=format!("{origin}/source");
    let variant=Arc::new(AtomicUsize::new(0));
    let tag=variant.clone();
    let schema=|v:usize| json!({"inbounds":[],"outbounds":(0..100).map(|i|json!({"tag":format!("out-{i}"),"protocol":{"type":"direct"}})).collect::<Vec<_>>(),"route":{"rules":[{"condition":{"type":"sni","values":[format!("qa-{v}.invalid")]},"action":{"type":"reject"}}],"final":{"type":"direct"},"rule_sets":[]}});
    std::thread::spawn(move || { for stream in listener.incoming() {
      let mut stream=stream.unwrap(); let mut reader=BufReader::new(stream.try_clone().unwrap());
      let mut conditional=false; let mut rule=false;
      loop {let mut line=String::new(); if reader.read_line(&mut line).unwrap()==0 || line=="\r\n"{break;}rule |= line.starts_with("GET /rule/"); conditional |= line.to_ascii_lowercase().starts_with("if-none-match:"); }
      if rule {
        if conditional {write!(stream,"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n").unwrap();}
        else {let source=zero_rule::protocol::decode_json(br#"{"version":1,"name":"fixture","rules":[{"type":"domain_suffix","value":"qa.invalid"}]}"#).unwrap();let (ir,_)=zero_rule::RuleSetCompiler.compile(source).unwrap();let bytes=zero_rule::zrs::encode(&ir).unwrap();write!(stream,"HTTP/1.1 200 OK\r\nETag: \"zrs\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();stream.write_all(&bytes).unwrap();} continue;
      }
      let n=tag.load(Ordering::SeqCst);
      if n==usize::MAX {assert!(conditional);write!(stream,"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n").unwrap();}
      else { let mut body=schema(n);body["route"]["rule_sets"]=json!((0..31).map(|i|json!({"tag":format!("rs-{i}"),"type":"url","format":"zrs","url":format!("{origin}/rule/{i}")})).collect::<Vec<_>>());let bytes=base64::engine::general_purpose::STANDARD.encode(body.to_string());write!(stream,"HTTP/1.1 200 OK\r\nETag: \"bench\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",bytes.len(),bytes).unwrap(); }
    }});
    let mut settings=AppConfig::default();crate::services::bypass::normalize(&mut settings).unwrap();settings.core.socket=Some(ep.path);
    let mut profiles=Vec::new();let mut subs=Vec::new();
    for active in [true,false]{let id=if active{"active"}else{"other"};let profile:ProxyConfigProfile=serde_json::from_value(json!({"id":id,"name":id,"kernel":"zero","format":"json","content":schema(0),"active":active,"updatedAtUnixMs":1,"capabilities":crate::models::proxy_config::ProxyConfigCapabilities::default()})).unwrap();profiles.push(profile);
    let sub:SubscriptionProfile=serde_json::from_value(json!({"id":id,"name":id,"url":url,"kernel":"zero","format":"zero","enabled":true,"targetProxyConfigId":id,"updatedAtUnixMs":1})).unwrap();subs.push(sub);}
    app_database::save_domain_data(dir.path(),&profiles,&subs).unwrap();app_config_store::save(&dir.path().join("app-config.json"),&settings).unwrap();domain_store::save_rule_sets_to_dir(dir.path(),&[]).unwrap();
    let state=AppState::with_domain_data(settings,profiles,subs,vec![],vec![]);
    {let mut p=state.runtime_host().process().lock().unwrap();p.status.state=crate::models::core_process::CoreProcessState::Running;p.status.pid=Some(core.0.id());}
    let mut context=tauri::generate_context!();context.config_mut().app.windows.clear();
    let app=tauri::Builder::default().any_thread().manage(state.clone()).build(context).unwrap();
    for id in ["other"] {
      let mut current=0;
      for round in 0..6 {
        for case in ["change","same","304"] {
          if case=="change"{current+=1;}
          tag_value(&variant,if case=="304"{usize::MAX}else{current});
          let start=Instant::now();
          let result=tauri::async_runtime::block_on(crate::commands::subscription::subscription_sync(app.handle().clone(),id.into())).unwrap();
          let command=start.elapsed().as_micros();
          let catalog=Instant::now();let list=crate::services::configuration_catalog::list(&state).unwrap();assert!(!serde_json::to_vec(&list).unwrap().is_empty());
          assert_eq!(result.target_proxy_config_id.as_deref(),Some(id)); eprintln!("BENCH {id} {case} {round} {command} {}",catalog.elapsed().as_micros());
        }
      }
    }
    assert!(core.0.try_wait().unwrap().is_none());
    fn tag_value(v:&AtomicUsize,n:usize){v.store(n,Ordering::SeqCst);}
}
