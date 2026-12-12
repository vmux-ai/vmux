#[derive(Clone)]
pub struct FocusClaim {
    element_id: std::borrow::Cow<'static, str>,
    caret: Caret,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Caret {
    AsIs,
    ToEnd,
}

impl FocusClaim {
    pub fn new(element_id: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        Self {
            element_id: element_id.into(),
            caret: Caret::AsIs,
        }
    }

    pub fn caret_at_end(mut self) -> Self {
        self.caret = Caret::ToEnd;
        self
    }

    pub fn request(self) {
        crate::transport::Host::focus_element(&self.element_id);
        if self.caret == Caret::ToEnd {
            crate::transport::Host::caret_to_end(&self.element_id);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusTrap {
    element_id: String,
}

impl FocusTrap {
    pub fn new(element_id: impl Into<String>) -> Self {
        Self {
            element_id: element_id.into(),
        }
    }

    pub fn activate(&self) {
        let id_json = serde_json::to_string(&self.element_id).unwrap_or_default();
        let script = format!(
            "(()=>{{const d=document.getElementById({id_json});if(!(d instanceof HTMLElement))return;(globalThis.__vmuxFocusStack??=[]).push(document.activeElement instanceof HTMLElement?document.activeElement:null);const c=(globalThis.__vmuxScrollLock??0)+1;globalThis.__vmuxScrollLock=c;if(c===1){{document.documentElement.style.overflow='hidden';}}const sel='a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex=\"-1\"])';const trap=(e)=>{{if(e.key!=='Tab')return;const list=Array.from(d.querySelectorAll(sel)).filter((el)=>el instanceof HTMLElement&&el.offsetParent!==null);if(list.length===0){{e.preventDefault();d.focus();return;}}const first=list[0],last=list[list.length-1],cur=document.activeElement;if(e.shiftKey){{if(cur===first||!d.contains(cur)){{e.preventDefault();last.focus();}}}}else if(cur===last||!d.contains(cur)){{e.preventDefault();first.focus();}}}};if(d.__vmuxTrap)d.removeEventListener('keydown',d.__vmuxTrap);d.__vmuxTrap=trap;d.addEventListener('keydown',trap);if(!d.contains(document.activeElement))d.focus();}})();"
        );
        crate::transport::Host::run_script(script);
    }

    pub fn deactivate(&self) {
        let id_json = serde_json::to_string(&self.element_id).unwrap_or_default();
        let script = format!(
            "(()=>{{const d=document.getElementById({id_json});if(d instanceof HTMLElement&&d.__vmuxTrap){{d.removeEventListener('keydown',d.__vmuxTrap);delete d.__vmuxTrap;}}const c=Math.max(0,(globalThis.__vmuxScrollLock??0)-1);globalThis.__vmuxScrollLock=c;if(c===0){{document.documentElement.style.overflow='';}}if(Array.isArray(globalThis.__vmuxFocusStack)){{const el=globalThis.__vmuxFocusStack.pop();if(el instanceof HTMLElement&&el.isConnected){{el.focus();}}}}}})();"
        );
        crate::transport::Host::run_script(script);
    }
}
