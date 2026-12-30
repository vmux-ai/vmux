use std::fmt;

use crate::transport::HostEffect;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatingCollision {
    pub element_id: String,
    pub margin_px: i32,
}

impl From<String> for FloatingCollision {
    fn from(element_id: String) -> Self {
        Self {
            element_id,
            margin_px: 8,
        }
    }
}

impl From<&str> for FloatingCollision {
    fn from(element_id: &str) -> Self {
        Self::from(element_id.to_string())
    }
}

impl From<FloatingCollision> for HostEffect {
    fn from(collision: FloatingCollision) -> Self {
        Self::RunScript {
            script: collision.to_string(),
        }
    }
}

impl fmt::Display for FloatingCollision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id_json = serde_json::to_string(&self.element_id).unwrap_or_default();
        let margin = self.margin_px;
        write!(
            f,
            "(()=>{{const el=document.getElementById({id_json});if(!(el instanceof HTMLElement))return;const vw=window.innerWidth||0,vh=window.innerHeight||0,m={margin};if(vw<=0||vh<=0)return;if(el.style.top)el.style.top='';if(el.style.bottom)el.style.bottom='';if(el.style.marginTop)el.style.marginTop='';if(el.style.marginBottom)el.style.marginBottom='';if(el.style.translate)el.style.translate='';const side=el.classList&&(el.classList.contains('top-1/2')||el.classList.contains('top-0'));const r=el.getBoundingClientRect();let dx=0,dy=0;if(!side){{if(r.bottom>vh-m&&r.top>vh-r.bottom){{el.style.top='auto';el.style.bottom='100%';el.style.marginTop='0';el.style.marginBottom='0.5rem';}}else if(r.top<m&&vh-r.bottom>r.top){{el.style.bottom='auto';el.style.top='100%';el.style.marginBottom='0';el.style.marginTop='0.5rem';}}}}const r2=el.getBoundingClientRect();if(r2.right>vw-m){{dx=(vw-m)-r2.right;}}else if(r2.left<m){{dx=m-r2.left;}}if(r2.bottom>vh-m){{dy=(vh-m)-r2.bottom;}}else if(r2.top<m){{dy=m-r2.top;}}if(dx!==0||dy!==0){{const cs=typeof getComputedStyle==='function'?getComputedStyle(el).translate:'';let bx=0,by=0;if(cs&&cs!=='none'){{const parts=cs.trim().split(/\\s+/);const px=(v)=>v&&v.endsWith('px')?parseFloat(v):0;bx=px(parts[0]);by=px(parts[1]);}}el.style.translate=`${{Math.round(bx+dx)}}px ${{Math.round(by+dy)}}px`;}}}})();"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[test]
    fn floating_collision_flips_vertically_and_shifts_horizontally_within_viewport() {
        let script = FloatingCollision::from("float-probe").to_string();
        let mut child = Command::new("node")
            .args(["-e", include_str!("floating_collision_test.js")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("Node is required for floating collision test");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
