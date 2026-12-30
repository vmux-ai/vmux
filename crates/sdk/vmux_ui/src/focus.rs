use std::borrow::Cow;

use crate::transport::HostEffect;

#[derive(Clone)]
pub struct FocusClaim {
    pub element_id: Cow<'static, str>,
    pub caret: Caret,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Caret {
    AsIs,
    ToEnd,
}

impl FocusClaim {
    pub fn new(element_id: impl Into<Cow<'static, str>>) -> Self {
        Self {
            element_id: element_id.into(),
            caret: Caret::AsIs,
        }
    }

    pub fn request(self) {
        let _ = bool::from(HostEffect::Focus {
            element: self.element_id.to_string(),
        });
        if self.caret == Caret::ToEnd {
            let _ = bool::from(HostEffect::CaretToEnd {
                element: self.element_id.into_owned(),
            });
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusTrap {
    pub element_id: String,
}

impl From<(&FocusTrap, bool)> for HostEffect {
    fn from((trap, active): (&FocusTrap, bool)) -> Self {
        let id_json = serde_json::to_string(&trap.element_id).unwrap_or_default();
        let script = if active {
            format!(
                "(()=>{{const id={id_json};const d=document.getElementById(id);if(!(d instanceof HTMLElement))return;const active=(globalThis.__vmuxActiveTraps??=new Map());if(active.has(id))return;(globalThis.__vmuxFocusStack??=[]).push(document.activeElement instanceof HTMLElement?document.activeElement:null);const c=(globalThis.__vmuxScrollLock??0)+1;globalThis.__vmuxScrollLock=c;if(c===1){{document.documentElement.style.overflow='hidden';}}const sel='a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex=\"-1\"])';const trap=(e)=>{{if(e.key!=='Tab'||!d.isConnected)return;const list=Array.from(d.querySelectorAll(sel)).filter((el)=>el instanceof HTMLElement&&el.offsetParent!==null);if(list.length===0){{e.preventDefault();d.focus();return;}}const first=list[0],last=list[list.length-1],cur=document.activeElement;if(e.shiftKey){{if(cur===first||cur===d||!d.contains(cur)){{e.preventDefault();last.focus();}}}}else if(cur===last||!d.contains(cur)){{e.preventDefault();first.focus();}}}};active.set(id,trap);document.addEventListener('keydown',trap,true);if(!d.contains(document.activeElement))d.focus();}})();"
            )
        } else {
            format!(
                "(()=>{{const id={id_json};const active=globalThis.__vmuxActiveTraps;if(!(active instanceof Map)||!active.has(id))return;const trap=active.get(id);active.delete(id);document.removeEventListener('keydown',trap,true);const c=Math.max(0,(globalThis.__vmuxScrollLock??0)-1);globalThis.__vmuxScrollLock=c;if(c===0){{document.documentElement.style.overflow='';}}if(Array.isArray(globalThis.__vmuxFocusStack)){{const el=globalThis.__vmuxFocusStack.pop();if(el instanceof HTMLElement&&el.isConnected){{el.focus();}}}}}})();"
            )
        };
        Self::RunScript { script }
    }
}
