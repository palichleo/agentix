use crate::{Input, Result, session::Desktop, workshop};
use serde_json::{Value, json};
use std::{env, fs, path::Path, sync::mpsc, thread};
use tao::{
    dpi::{LogicalSize, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{IconExtWindows, WindowExtWindows},
    window::{Icon, Theme, Window, WindowBuilder},
};
use wry::{NewWindowResponse, WebViewBuilder};

fn document(root: &Path, key: &str) -> Result<String> {
    let ui = root.join("apps/view");
    let script = fs::read_to_string(ui.join("dist/view.js"))?.replace("__DESKTOP_KEY__", key);
    Ok(fs::read_to_string(ui.join("index.html"))?
        .replace("<!--orbit-->", &crate::orbit::illustration())
        .replace("/*style*/", &fs::read_to_string(ui.join("style.css"))?)
        .replace("/*view*/", &script))
}

fn logo(size: u32) -> Result<Icon> {
    Ok(Icon::from_resource(1, Some(PhysicalSize::new(size, size)))?)
}

fn set_icons(window: &Window, scale: f64) -> Result<()> {
    window.set_window_icon(Some(logo((16.0 * scale).round() as u32)?));
    window.set_taskbar_icon(Some(logo((32.0 * scale).round() as u32)?));
    Ok(())
}

pub fn run() -> Result<()> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_owned();
    let preview = workshop::preview();
    let root = if preview {
        let exe = env::current_exe()?;
        let dir = exe.ancestors().nth(3).ok_or("Essai introuvable")?;
        if workshop::base(dir) != dir {
            dir.to_owned()
        } else {
            return Err("Essai introuvable".into());
        }
    } else {
        project
    };
    let _preview_lock = if preview {
        Some(workshop::preview_lock(&root)?)
    } else {
        None
    };
    let event_loop = EventLoopBuilder::<Value>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(if preview {
            "Agentix · Essai séparé"
        } else {
            "Agentix"
        })
        .with_theme(Some(Theme::Dark))
        .with_inner_size(LogicalSize::new(1180.0, 790.0))
        .with_min_inner_size(LogicalSize::new(720.0, 580.0))
        .build(&event_loop)?;
    set_icons(&window, window.scale_factor())?;
    let (tx, rx) = mpsc::channel();
    let input = tx.clone();
    let base = workshop::base(&root).to_owned();
    let key = uuid::Uuid::new_v4().to_string();
    let token = key.clone();
    let html = document(&root, &key).unwrap_or_else(|_| {
        "<body style='background:#101116;color:white;font:18px Segoe UI;padding:48px'>\
         Lance npm run build dans le projet pour compiler la vue.</body>"
            .into()
    });
    let proxy = event_loop.create_proxy();
    let (dictation, mut worker) = crate::dictation::start(move |value| {
        let _ = proxy.send_event(value);
    });
    let microphone = dictation.clone();
    let current = std::sync::Arc::new(std::sync::Mutex::new(html));
    let page = current.clone();
    let webview = WebViewBuilder::new()
        .with_background_color((14, 15, 20, 255))
        .with_incognito(true)
        .with_devtools(false)
        .with_custom_protocol("assistant".into(), move |_, req| {
            let home = req.uri().path() == "/";
            wry::http::Response::builder()
                .status(if home { 200 } else { 404 })
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Cache-Control", "no-store")
                .body(if home {
                    page.lock().unwrap().as_bytes().to_vec()
                } else {
                    Vec::new()
                })
                .unwrap()
                .map(Into::into)
        })
        .with_url("assistant://localhost/")
        .with_navigation_handler(|url| {
            matches!(
                url.as_str(),
                "http://assistant.localhost/" | "https://assistant.localhost/"
            )
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            if let Some(payload) = req.body().strip_prefix(&token) {
                if let Some(data) = payload.strip_prefix("dictation:") {
                    if let Ok(request) = serde_json::from_str(data) {
                        let _ = microphone.send(request);
                    }
                } else if let Ok(action) = serde_json::from_str(payload) {
                    let _ = input.send(Input::Ui(action));
                }
            }
        })
        .build(&window)?;
    let proxy = event_loop.create_proxy();
    let messages = tx.clone();
    let mut handler = Some(thread::spawn(move || {
        let emit = |value| {
            let _ = proxy.send_event(value);
        };
        let mut desktop = Desktop::open(root, messages, &emit);
        for input in rx {
            if matches!(input, Input::Close) {
                if let Ok(app) = &mut desktop {
                    let _ = app.handle(input);
                }
                break;
            }
            if let Err(message) = match &mut desktop {
                Ok(app) => app.handle(input).map_err(|e| e.to_string()),
                Err(err) => Err(err.to_string()),
            } {
                emit(json!({"kind":"error","text":message}));
            }
        }
    }));
    event_loop.run(move |event, _, control| {
        *control = ControlFlow::Wait;
        match event {
            Event::UserEvent(message) => {
                if message["kind"]=="reload" {
                    if let Ok(html)=document(&base,&key) {
                        *current.lock().unwrap()=html;
                        let _=webview.evaluate_script("location.reload()");
                    } else {
                        let _=webview.evaluate_script("window.receive({kind:'error',text:'Interface illisible. Ferme puis relance l’application.'})");
                    }
                    return;
                }
                let _ = webview.evaluate_script(&format!("window.receive({message})"));
            }
            Event::WindowEvent {
                event: WindowEvent::ScaleFactorChanged { scale_factor, .. },
                ..
            } => {
                let _ = set_icons(&window, scale_factor);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                window.set_visible(false);
                let _ = tx.send(Input::Close);
                *control = ControlFlow::Exit;
            }
            Event::LoopDestroyed => {
                let _ = dictation.send(crate::dictation::Request::Close);
                if let Some(handle) = worker.take() { let _ = handle.join(); }
                let _ = tx.send(Input::Close);
                if let Some(worker) = handler.take() {
                    let _ = worker.join();
                }
            }
            _ => (),
        }
    })
}

#[test]
fn loads_embedded_icons() -> Result<()> {
    for size in [16, 20, 24, 28, 32, 40, 48, 64, 80, 96, 128, 256] {
        logo(size)?;
    }
    Ok(())
}

#[test]
#[ignore = "Requires a Windows desktop, WebView2 and compiled TypeScript"]
fn chat_and_sandbox_preview() -> Result<()> {
    use tao::platform::{run_return::EventLoopExtRunReturn, windows::EventLoopBuilderExtWindows};
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut draft = workshop::Draft::open(root)?;
    draft.call(json!({"tool":"write_file","args":{"path":"apps/view/src/view.ts",
        "content":format!("{}\nparent.postMessage(document.getElementById('model-name')?.textContent,'*')",fs::read_to_string(root.join("apps/view/src/view.ts"))?)}}))?;
    let card = draft.card(root);
    assert!(card["html"].is_string(), "{:?}", card["issue"]);
    let mut events = EventLoopBuilder::<String>::with_user_event()
        .with_any_thread(true)
        .build();
    let window = WindowBuilder::new().with_visible(false).build(&events)?;
    let proxy = events.create_proxy();
    let html = document(root, "test-key")?;
    let view = WebViewBuilder::new()
        .with_incognito(true)
        .with_custom_protocol("assistant".into(), move |_, _| {
            wry::http::Response::builder()
                .header("Content-Type", "text/html; charset=utf-8")
                .body(html.clone().into_bytes().into())
                .unwrap()
        })
        .with_url("assistant://localhost/")
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(req.body().clone());
        })
        .build(&window)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut passed = false;
    events.run_return(|event,_,control|{
        *control=ControlFlow::WaitUntil(deadline);
        if std::time::Instant::now()>=deadline { *control=ControlFlow::Exit; return; }
        if let Event::UserEvent(msg)=event{
            println!("event {msg}");
            if msg.starts_with("test-key") && msg.contains("ready"){
                let js=r#"
                const tell = text=>window.ipc.postMessage(text);
                window.onerror = message=>tell(String(message));
                const by=id=>document.getElementById(id);
                const snapshot={kind:'state',model:'nemochonk',contextTokens:98304,messageBytes:88000,page:'chat',recent:[],entries:[],session:'demo',loaded:null,busy:false};
                receive({kind:'init',installed:['simulation','nemochonk','qwen4q3','haru'],name:'',liveEnabled:true});
                receive(snapshot);
                const brand=document.querySelector('.brand');
                if(brand.querySelector('use').getAttribute('href')!=='#logo' ||
                   brand.querySelector('svg').getBBox().width<28 || brand.scrollWidth>brand.clientWidth)
                    throw Error('brand');
                if(by('thinking-picker').hidden || by('thinking').value!=='medium' ||
                   Array.from(by('thinking').options,o=>o.value).join()!=='instant,medium,high,ultra')throw Error('thinking');
                const center=id=>{const r=by(id).getBoundingClientRect();return r.top+r.height/2};
                const bar=by('thinking-picker').parentElement;
                for(const width of [540,380,315]){
                  bar.style.width=width+'px';
                  for(const mode of ['medium','instant']){
                    by('thinking').value=mode;
                    if(['model','thinking','attach','dictate','speak'].some(id=>Math.abs(center(id)-center('submit'))>1))
                      throw Error('controls alignment '+width);
                    if(bar.scrollWidth>width || by('model').offsetWidth<54)throw Error('controls overflow '+width);
                  }
                }
                bar.style.width='';
                by('thinking').value='instant';
                receive({...snapshot,busy:true});
                if(!by('thinking').disabled)throw Error('thinking busy');
                receive(snapshot);
                if(by('thinking').disabled || by('thinking').value!=='instant')throw Error('thinking reset');
                if(by('prompt').maxLength!==88000 || !by('context').textContent.replace(/\s/g,'').includes('98304'))throw Error('context');
                if(!by('speed').hidden || by('context').textContent.includes('—'))throw Error('idle metrics');
                if (!by('toggle').closest('aside') || by('attach').nextElementSibling!==by('picker') ||
                    by('speak').hidden || by('speak').nextElementSibling!==by('dictate') ||
                    by('dictate').nextElementSibling!==by('submit')) throw Error('controls');
                by('prompt').value='Bonjour monde';
                by('prompt').setSelectionRange(8,8);
                if(!isSecureContext || !navigator.mediaDevices?.getUserMedia) throw Error('microphone API');
                navigator.mediaDevices.getUserMedia=()=>new Promise(()=>{});
                crypto.randomUUID=()=> 'current';
                by('dictate').click();
                if(!by('submit').disabled) throw Error('dictation send');
                document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape'}));
                if(!by('dictation-status').hidden) throw Error('dictation cancel');
                by('dictate').click();
                receive({kind:'dictation',id:'old',text:'ignoré'});
                receive({kind:'dictation',id:'current',text:'le'});
                if(by('prompt').value!=='Bonjour le monde') throw Error('dictation');
                by('prompt').value='';
                by('toggle').click();
                if (!by('toggle').offsetWidth || by('recent').querySelector('p').offsetWidth) throw Error('sidebar');
                by('toggle').click();
                by('model').click();
                if(by('menu').getBoundingClientRect().bottom>by('model').getBoundingClientRect().top ||
                   by('menu').getBoundingClientRect().top<0) throw Error('picker');
                by('atelier').click();
                if(by('atelier').getAttribute('aria-pressed')!=='true' || !by('model-name').textContent.includes('NemoChonk'))throw Error('atelier');
                receive({kind:'metrics',used:123,rate:24.5});
                if(by('speed').hidden || !by('speed').textContent.includes('24,5') || !by('context').textContent.includes('123'))throw Error('metrics');
                receive({...snapshot,page:'memory'});
                if(by('heading').textContent!=='Mémoire' || by('back').hidden)throw Error('memory');
                receive({...snapshot,page:'voice',model:'haru'});
                if(by('call').hidden || by('back').hidden)throw Error('voice');
                receive({kind:'state',model:'simulation',page:'chat',recent:[],entries:[],session:'demo',loaded:null,busy:false});
                if(!by('thinking-picker').hidden)throw Error('simulation thinking');
                const request='Modifie la couleur\npuis vérifie le résultat.';
                receive({kind:'start',text:request,workshop:true});
                receive({kind:'workStep'});
                receive({kind:'reasoning',text:'Détail local'});
                receive({kind:'workText',text:'Je vérifie la feuille de style.'});
                receive({kind:'tool',title:'Lecture · style.css'});
                receive({kind:'toolResult',detail:'color: red',display:'color: red\n'.repeat(200),failed:false,changes:0});
                const check=(v,m)=>{if(!v)throw Error(m)};
                check(by('work-prompt').textContent===request && by('work-message').textContent.startsWith('Je vérifie'),'prompt');
                check(by('work-history').textContent.includes('Détail local') && !by('work-live').textContent.includes('Détail local'),'reasoning');
                const pane=by('work-code'), rect=pane.getBoundingClientRect();
                check(rect.height>100 && rect.width>200 && pane.scrollHeight>pane.clientHeight,'geometry '+rect.width+' '+rect.height);
                check(!by('chatlog').offsetHeight && by('work-history').getBoundingClientRect().left>=rect.right,'scroll');
                by('work-close').click();
                check(by('work-history').hidden && pane.clientWidth>rect.width,'collapse');
                by('work-toggle').click();
                receive({kind:'workStep'});
                receive({kind:'writing',path:'style.css',text:'<b>bleu</b>'});
                check(pane.textContent==='<b>bleu</b>' && !pane.querySelector('b'),'preview');
                document.querySelector('.work-item.tool').click();
                receive({kind:'tool',title:'Modification · style.css'});
                receive({kind:'toolResult',detail:'ok',failed:false,changes:1,change:{line:2,path:'style.css',removed:'red',added:'blue'}});
                check(pane.textContent.includes('color: red'),'pinned');
                by('work-return').click();
                check(pane.querySelector('.added').textContent.includes('blue') && by('work-count').textContent==='1 fichier modifié','diff');
                receive({kind:'workStep'});
                receive({kind:'workText',text:'Terminé'});
                check(pane.textContent==='Terminé','stream');
                receive({kind:'markdown',parts:['Terminé']});
                check(by('work-live').hidden && !by('work-history').hidden,'final');
                window.onmessage=e=>tell(e.origin+' '+e.data);
                document.addEventListener('securitypolicyviolation',e=>tell(e.violatedDirective+' '+e.blockedURI));
                receive({kind:'state',model:'simulation',page:'chat',recent:[],entries:[{source:'assistant',content:'Terminé'}],session:'demo',loaded:null,busy:false,changes:1});
                document.querySelector('.work-item.tool').click();
                check(!by('work-live').hidden && pane.textContent.includes('color: red'),'replay');
                by('work-return').click();
                check(by('work-live').hidden && by('messages').textContent.includes('Terminé'),'back');
                check(document.querySelector('.assistant strong svg').getBBox().width>=20,'assistant logo');
                receive({kind:'archiveStart',session:'demo'});
                const archived=item=>receive({kind:'archiveItem',session:'demo',item});
                archived({kind:'run',prompt:'Ancienne demande',complete:true});
                archived({kind:'reasoning',text:'Analyse sauvegardée'});
                archived({kind:'tool',title:'Lecture · archive.css'});
                archived({kind:'toolResult',detail:'<b>archive</b>',failed:false});
                receive({kind:'archiveItem',session:'autre',item:{kind:'reasoning',text:'privé'}});
                receive({kind:'archiveEnd',session:'demo'});
                check(by('work-live').hidden && !by('work-list').textContent.includes('privé'),'archive passive');
                check(by('work-history').hidden && !by('work-toggle').hidden && !by('home').classList.contains('has-history'),'archive folded');
                by('work-toggle').click();
                check(!by('work-history').hidden,'archive available');
                document.querySelector('.work-item.reasoning').click();
                check(pane.textContent==='Analyse sauvegardée' && by('work-prompt').textContent==='Ancienne demande','archive reasoning');
                document.querySelector('.work-item.tool').click();
                check(pane.textContent==='<b>archive</b>' && !pane.querySelector('b'),'archive tool');
                by('work-return').click();
                receive(CARD);
                if(!document.querySelector('iframe'))throw Error('preview');
                if(document.querySelector('dialog[open]'))throw Error('modal');
                "#.replace("CARD",&card.to_string());
                view.evaluate_script(&format!("try {{ {js} }} catch(err) {{ window.ipc.postMessage(String(err)+' '+err.stack) }}")).unwrap();
            }else if msg.starts_with("null Qwen"){passed=true;*control=ControlFlow::Exit;}

        }
    });
    assert!(passed, "Aperçu absent ou origine incorrecte");
    Ok(())
}

#[cfg(test)]
pub fn pasted_image(root: &Path, model: crate::Model) -> Result<crate::Action> {
    use tao::platform::{run_return::EventLoopExtRunReturn, windows::EventLoopBuilderExtWindows};
    let mut events = EventLoopBuilder::<String>::with_user_event()
        .with_any_thread(true)
        .build();
    let window = WindowBuilder::new().with_visible(false).build(&events)?;
    let proxy = events.create_proxy();
    let view = WebViewBuilder::new()
        .with_incognito(true)
        .with_html(document(root, "test-key")?)
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(req.body().clone());
        })
        .build(&window)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    let mut sent = None;
    events.run_return(|event,_,control|{
        *control=ControlFlow::WaitUntil(deadline);
        if std::time::Instant::now()>=deadline { *control=ControlFlow::Exit; return; }
        if let Event::UserEvent(msg)=event && let Some(payload)=msg.strip_prefix("test-key"){
            match serde_json::from_str::<crate::Action>(payload).unwrap(){
                crate::Action::Ready=>view.evaluate_script(&r#"
                    const model='TEST_MODEL';
                    receive({kind:'init',installed:[model],vision:[model],name:'',liveEnabled:false});
                    receive({kind:'state',model,page:'chat',recent:[],entries:[],session:'demo',loaded:null,busy:false});
                    const canvas=document.createElement('canvas');
                    canvas.width=2048; canvas.height=1100;
                    const g=canvas.getContext('2d');
                    g.fillStyle='white';g.fillRect(0,0,2048,1100);
                    g.fillStyle='green';
                    if (model === 'nemochonk') {
                      g.beginPath();g.moveTo(535,220);g.lineTo(185,850);g.lineTo(885,850);g.closePath();g.fill();
                    } else g.fillRect(235,250,600,600);
                    g.fillStyle='orange';g.beginPath();g.arc(1500,550,300,0,Math.PI*2);g.fill();
                    const by=id=>document.getElementById(id);
                    if (model === 'qwen4q3') by('atelier').click();
                    by('thumbnail').onload=()=>{
                      if(by('thumbnail').naturalWidth!==1600 || by('attachment').hidden)return;
                      by('prompt').value='Décris les formes et leurs couleurs à gauche et à droite de cette image. Une phrase, sans modifier les fichiers.';
                      by('submit').click();
                    };
                    canvas.toBlob(blob=>{
                       const data=new DataTransfer();
                       data.items.add(new File([blob],'test.png',{type:'image/png'}));
                       document.dispatchEvent(new ClipboardEvent('paste',{clipboardData:data}));
                    });
                "#.replace("TEST_MODEL", model.id())).unwrap(),
                action @ (crate::Action::Develop{..} | crate::Action::Ask{..})=>{sent=Some(action);*control=ControlFlow::Exit;}
                _=>()
            }
        }
    });
    sent.ok_or_else(|| "Envoi depuis le presse-papiers absent".into())
}
