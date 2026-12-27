pub struct InteractionScript(pub [i32; 4]);

impl From<InteractionScript> for (i32, i32) {
    fn from(script: InteractionScript) -> Self {
        (
            script.0[0].saturating_add(script.0[2] / 2),
            script.0[1].saturating_add(script.0[3] / 2),
        )
    }
}

pub struct ViewportBoundsCheck(pub InteractionScript, pub Option<(i32, i32)>);

impl From<ViewportBoundsCheck> for bool {
    fn from(ViewportBoundsCheck(script, viewport): ViewportBoundsCheck) -> Self {
        let (cx, cy) = <(i32, i32)>::from(script);
        if cx < 0 || cy < 0 {
            return false;
        }
        viewport.is_none_or(|(width, height)| cx < width && cy < height)
    }
}

pub struct ClickScript(pub [i32; 4]);

impl From<ClickScript> for String {
    fn from(script: ClickScript) -> Self {
        let (cx, cy) = <(i32, i32)>::from(InteractionScript(script.0));
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();el.click();}})()"
        )
    }
}

pub struct FillScript<'a> {
    pub bbox: [i32; 4],
    pub value: &'a str,
    pub submit: bool,
}

impl From<FillScript<'_>> for String {
    fn from(script: FillScript<'_>) -> Self {
        let (cx, cy) = <(i32, i32)>::from(InteractionScript(script.bbox));
        let encoded = serde_json::to_string(script.value).unwrap_or_else(|_| "\"\"".into());
        let submit_js = if script.submit {
            "if(el.form&&typeof el.form.requestSubmit==='function'){el.form.requestSubmit();}else{el.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true}));}"
        } else {
            ""
        };
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();const proto=el instanceof HTMLInputElement?HTMLInputElement.prototype:el instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:null;const setter=proto?Object.getOwnPropertyDescriptor(proto,'value')?.set:null;if(setter){{setter.call(el,{encoded});}}else if('value' in el){{el.value={encoded};}}else{{el.textContent={encoded};}}el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));{submit_js}}})()"
        )
    }
}

pub struct HoverScript(pub [i32; 4]);

impl From<HoverScript> for String {
    fn from(script: HoverScript) -> Self {
        let (cx, cy) = <(i32, i32)>::from(InteractionScript(script.0));
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;const init={{bubbles:true,cancelable:true,clientX:{cx},clientY:{cy}}};for(const t of ['pointerover','pointerenter','mouseover','mouseenter','pointermove','mousemove'])el.dispatchEvent(new MouseEvent(t,init));}})()"
        )
    }
}

pub struct SelectScript<'a> {
    pub bbox: [i32; 4],
    pub value: &'a str,
}

impl From<SelectScript<'_>> for String {
    fn from(script: SelectScript<'_>) -> Self {
        let (cx, cy) = <(i32, i32)>::from(InteractionScript(script.bbox));
        let encoded = serde_json::to_string(script.value).unwrap_or_else(|_| "\"\"".into());
        format!(
            "(()=>{{const hit=document.elementFromPoint({cx},{cy});const el=hit&&hit.closest?hit.closest('select')||hit:hit;if(!(el instanceof HTMLSelectElement))return;el.focus();const want={encoded};const opt=Array.from(el.options).find(o=>o.value===want||(o.textContent||'').trim()===want);if(!opt)return;el.value=opt.value;el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));}})()"
        )
    }
}

pub struct ScrollScript<'a> {
    pub to: Option<&'a str>,
    pub delta: Option<i32>,
    pub anchor: Option<[i32; 4]>,
}

impl From<ScrollScript<'_>> for String {
    fn from(script: ScrollScript<'_>) -> Self {
        let mode = match (script.to, script.delta) {
            (Some("top"), _) => {
                "if(t===window)window.scrollTo(0,0);else t.scrollTop=0;".to_string()
            }
            (Some("bottom"), _) => {
                "if(t===window)window.scrollTo(0,document.documentElement.scrollHeight);else t.scrollTop=t.scrollHeight;"
                    .to_string()
            }
            (_, Some(d)) => {
                format!("if(t===window)window.scrollBy(0,{d});else t.scrollTop+={d};")
            }
            _ => String::new(),
        };
        let point = match script.anchor {
            Some(bbox) => {
                let (cx, cy) = <(i32, i32)>::from(InteractionScript(bbox));
                format!("const seed=document.elementFromPoint({cx},{cy});")
            }
            None => "const seed=null;".to_string(),
        };
        format!(
            "(()=>{{const ok=(e)=>e&&e.scrollHeight>e.clientHeight+1&&/(auto|scroll|overlay)/.test(getComputedStyle(e).overflowY||'');{point}let t=null;for(let n=seed;n;n=n.parentElement){{if(ok(n)){{t=n;break;}}}}if(!t){{const doc=document.documentElement;if(doc&&doc.scrollHeight>window.innerHeight+1)t=window;else{{let best=0;for(const e of document.querySelectorAll('*')){{if(ok(e)){{const r=e.getBoundingClientRect();const a=r.width*r.height;if(a>best){{best=a;t=e;}}}}}}}}}}if(!t)t=window;{mode}}})()"
        )
    }
}

pub struct KeyChordScript<'a> {
    pub chord: &'a str,
    pub anchor: Option<[i32; 4]>,
}

impl From<KeyChordScript<'_>> for String {
    fn from(script: KeyChordScript<'_>) -> Self {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut meta = false;
        let mut key = script.chord.trim();
        for part in script.chord.split('+') {
            let trimmed = part.trim();
            match trimmed.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                "meta" | "cmd" | "command" | "super" => meta = true,
                _ => key = trimmed,
            }
        }
        let encoded_key = serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into());
        let focus_js = match script.anchor {
            Some(b) => {
                let (cx, cy) = <(i32, i32)>::from(InteractionScript(b));
                format!(
                    "const hit=document.elementFromPoint({cx},{cy});if(hit&&typeof hit.focus==='function')hit.focus();"
                )
            }
            None => String::new(),
        };
        let enter_submit = if key == "Enter" && !ctrl && !alt && !shift && !meta {
            "if(ok&&el&&!(el instanceof HTMLTextAreaElement)&&el.form&&typeof el.form.requestSubmit==='function')el.form.requestSubmit();"
        } else {
            ""
        };
        format!(
            "(()=>{{{focus_js}const el=document.activeElement||document.body;if(!el)return;const init={{key:{encoded_key},bubbles:true,cancelable:true,ctrlKey:{ctrl},altKey:{alt},shiftKey:{shift},metaKey:{meta}}};const ok=el.dispatchEvent(new KeyboardEvent('keydown',init));el.dispatchEvent(new KeyboardEvent('keyup',init));{enter_submit}}})()"
        )
    }
}
