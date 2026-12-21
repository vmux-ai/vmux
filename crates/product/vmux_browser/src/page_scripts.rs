pub(crate) struct InteractionScript(pub(crate) [i32; 4]);

impl InteractionScript {
    pub(crate) fn click_js(bbox: [i32; 4]) -> String {
        let (cx, cy) = Self(bbox).center();
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();el.click();}})()"
        )
    }

    pub(crate) fn fill_js(bbox: [i32; 4], value: &str, submit: bool) -> String {
        let (cx, cy) = Self(bbox).center();
        let encoded = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
        let submit_js = if submit {
            "if(el.form&&typeof el.form.requestSubmit==='function'){el.form.requestSubmit();}else{el.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true}));}"
        } else {
            ""
        };
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();const proto=el instanceof HTMLInputElement?HTMLInputElement.prototype:el instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:null;const setter=proto?Object.getOwnPropertyDescriptor(proto,'value')?.set:null;if(setter){{setter.call(el,{encoded});}}else if('value' in el){{el.value={encoded};}}else{{el.textContent={encoded};}}el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));{submit_js}}})()"
        )
    }

    pub(crate) fn hover_js(bbox: [i32; 4]) -> String {
        let (cx, cy) = Self(bbox).center();
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;const init={{bubbles:true,cancelable:true,clientX:{cx},clientY:{cy}}};for(const t of ['pointerover','pointerenter','mouseover','mouseenter','pointermove','mousemove'])el.dispatchEvent(new MouseEvent(t,init));}})()"
        )
    }

    pub(crate) fn select_js(bbox: [i32; 4], value: &str) -> String {
        let (cx, cy) = Self(bbox).center();
        let encoded = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
        format!(
            "(()=>{{const hit=document.elementFromPoint({cx},{cy});const el=hit&&hit.closest?hit.closest('select')||hit:hit;if(!(el instanceof HTMLSelectElement))return;el.focus();const want={encoded};const opt=Array.from(el.options).find(o=>o.value===want||(o.textContent||'').trim()===want);if(!opt)return;el.value=opt.value;el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));}})()"
        )
    }

    pub(crate) fn center(self) -> (i32, i32) {
        (
            self.0[0].saturating_add(self.0[2] / 2),
            self.0[1].saturating_add(self.0[3] / 2),
        )
    }

    pub(crate) fn in_viewport(self, viewport: Option<(i32, i32)>) -> bool {
        let (cx, cy) = self.center();
        if cx < 0 || cy < 0 {
            return false;
        }
        viewport.is_none_or(|(width, height)| cx < width && cy < height)
    }
}

pub(crate) struct ScrollScript<'a> {
    pub(crate) to: Option<&'a str>,
    pub(crate) delta: Option<i32>,
    pub(crate) anchor: Option<[i32; 4]>,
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
                let (cx, cy) = InteractionScript(bbox).center();
                format!("const seed=document.elementFromPoint({cx},{cy});")
            }
            None => "const seed=null;".to_string(),
        };
        format!(
            "(()=>{{const ok=(e)=>e&&e.scrollHeight>e.clientHeight+1&&/(auto|scroll|overlay)/.test(getComputedStyle(e).overflowY||'');{point}let t=null;for(let n=seed;n;n=n.parentElement){{if(ok(n)){{t=n;break;}}}}if(!t){{const doc=document.documentElement;if(doc&&doc.scrollHeight>window.innerHeight+1)t=window;else{{let best=0;for(const e of document.querySelectorAll('*')){{if(ok(e)){{const r=e.getBoundingClientRect();const a=r.width*r.height;if(a>best){{best=a;t=e;}}}}}}}}}}if(!t)t=window;{mode}}})()"
        )
    }
}

pub(crate) struct KeyChordScript<'a> {
    pub(crate) chord: &'a str,
    pub(crate) anchor: Option<[i32; 4]>,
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
                let (cx, cy) = InteractionScript(b).center();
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
