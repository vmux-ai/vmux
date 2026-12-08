use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_ecs::PageMetadata;
use vmux_ecs::browser::SensitiveUrl;
use vmux_setting::AutoRejectCookiesSetting;

use crate::WebviewLoadCompleted;

pub(crate) struct CookieConsentUrl<'a>(pub &'a str);

impl CookieConsentUrl<'_> {
    pub(crate) fn should_inject(&self) -> bool {
        let url = self.0.trim();
        (url.starts_with("http://") || url.starts_with("https://"))
            && !SensitiveUrl(url).is_sensitive()
    }
}

const AUTO_REJECT_COOKIE_BANNERS_JS: &str = r#"(()=>{
if(window.__vmuxCookieRejectInstalled)return;
window.__vmuxCookieRejectInstalled=true;
const exactSelectors=[
  '#onetrust-reject-all-handler',
  '.ot-pc-refuse-all-handler',
  '#didomi-notice-disagree-button',
  '.didomi-continue-without-agreeing',
  '#CybotCookiebotDialogBodyButtonDecline',
  'button[data-testid="uc-deny-all-button"]',
  'button[data-testid="reject-all-button"]',
  '.cmplz-deny',
  '.cc-deny'
];
const rejectLabels=[
  'reject all','reject non-essential','reject optional','only essential',
  'essential only','essential cookies only','necessary only','only necessary',
  'use necessary cookies only','decline','decline all','disagree',
  'reject the use of cookies','continue without accepting','tout refuser','refuser tout',
  'continuer sans accepter','alle ablehnen','nur notwendige','nur erforderliche',
  'rechazar todo','rifiuta tutto','alles afwijzen','odrzuć wszystko',
  'rejeitar tudo','отклонить все','відхилити все','すべて拒否','必須のみ',
  '모두 거부','全部拒绝','全部拒絕'
];
const isVisible=el=>{
  if(!el||el.disabled)return false;
  const r=el.getBoundingClientRect();
  return r.width>4&&r.height>4&&getComputedStyle(el).visibility!=='hidden';
};
const clean=s=>(s||'').trim().toLowerCase().replace(/\s+/g,' ');
const matchesReject=el=>{
  const candidates=[clean(el.innerText),clean(el.textContent),clean(el.value),clean(el.getAttribute('aria-label'))].filter(Boolean);
  return candidates.some(c=>rejectLabels.some(l=>c===l||(l.length>=12&&c.startsWith(l))));
};
const tryClick=()=>{
  for(const sel of exactSelectors){
    const el=document.querySelector(sel);
    if(isVisible(el)){el.click();return true;}
  }
  const host=location.hostname.toLowerCase();
  const isConsentHost=host.startsWith('consent.google.')||host.startsWith('consent.youtube.');
  const containers=isConsentHost
    ?[document]
    :Array.from(document.querySelectorAll('[role="dialog"],[role="alertdialog"],[id*="cookie" i],[class*="cookie" i],[id*="consent" i],[class*="consent" i],[id*="privacy" i],[class*="privacy" i],.qc-cmp2-container'));
  for(const root of containers){
    if(root!==document){
      const txt=(root.innerText||'').toLowerCase();
      if(!/(cookie|consent|privacy|rgpd|gdpr|données|プライバシー|クッキー)/.test(txt))continue;
    }
    const btns=root.querySelectorAll('button,[role="button"],a[role="button"],input[type="submit"],input[type="button"]');
    for(const el of btns){
      if(!isVisible(el))continue;
      if(matchesReject(el)){el.click();return true;}
    }
  }
  return false;
};
const schedule=[0,400,1200,2600];
let done=false;
for(const ms of schedule){
  setTimeout(()=>{if(!done&&tryClick())done=true;},ms);
}
})();"#;

pub(crate) fn auto_reject_banners(
    mut loaded: MessageReader<WebviewLoadCompleted>,
    setting: Option<Single<&AutoRejectCookiesSetting>>,
    metadata: Query<&PageMetadata>,
    browsers: NonSend<Browsers>,
) {
    if setting.is_some_and(|flag| !flag.0) {
        return;
    }
    for event in loaded.read() {
        let Ok(meta) = metadata.get(event.webview) else {
            continue;
        };
        if CookieConsentUrl(&meta.url).should_inject() {
            browsers.execute_js(&event.webview, AUTO_REJECT_COOKIE_BANNERS_JS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_consent_policy_targets_public_web_pages_and_skips_internal_or_sensitive_urls() {
        assert!(CookieConsentUrl("https://consent.youtube.com/m?continue=...").should_inject());
        assert!(CookieConsentUrl("https://www.google.com/travel/flights").should_inject());
        assert!(CookieConsentUrl("https://www.flytap.com/").should_inject());
        assert!(!CookieConsentUrl("vmux://start/").should_inject());
        assert!(!CookieConsentUrl("file:///tmp/notes.md").should_inject());
        assert!(!CookieConsentUrl("about:blank").should_inject());
        assert!(!CookieConsentUrl("https://billing.stripe.com/p/login").should_inject());
    }

    #[test]
    fn auto_reject_script_only_clicks_reject_or_essential_handlers() {
        assert!(AUTO_REJECT_COOKIE_BANNERS_JS.contains("#onetrust-reject-all-handler"));
        assert!(AUTO_REJECT_COOKIE_BANNERS_JS.contains("consent.youtube."));
        assert!(AUTO_REJECT_COOKIE_BANNERS_JS.contains("tout refuser"));
        assert!(!AUTO_REJECT_COOKIE_BANNERS_JS.contains("accept all"));
    }
}
