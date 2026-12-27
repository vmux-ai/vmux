pub struct SensitiveUrl<'a>(pub &'a str);

impl From<SensitiveUrl<'_>> for bool {
    fn from(url: SensitiveUrl<'_>) -> Self {
        let lower = url.0.trim().to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return false;
        }
        const PATTERNS: [&str; 16] = [
            "bank",
            "billing",
            "checkout",
            "stripe.com",
            "paypal.com",
            "wise.com",
            "revolut.com",
            "chase.com",
            "americanexpress.com",
            "coinbase.com",
            "fidelity.com",
            "vanguard.com",
            "schwab.com",
            "/invoices",
            "/payment",
            "/transfer",
        ];
        PATTERNS.iter().any(|pattern| lower.contains(pattern))
    }
}

pub struct CookieConsentUrl<'a>(pub &'a str);

impl From<CookieConsentUrl<'_>> for bool {
    fn from(value: CookieConsentUrl<'_>) -> Self {
        let url = value.0.trim();
        (url.starts_with("http://") || url.starts_with("https://"))
            && !bool::from(SensitiveUrl(url))
    }
}

pub const AUTO_REJECT_COOKIE_BANNERS_JS: &str = r#"(()=>{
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_consent_policy_targets_public_web_pages_and_skips_internal_or_sensitive_urls() {
        assert!(bool::from(CookieConsentUrl(
            "https://consent.youtube.com/m?continue=..."
        )));
        assert!(bool::from(CookieConsentUrl(
            "https://www.google.com/travel/flights"
        )));
        assert!(bool::from(CookieConsentUrl("https://www.flytap.com/")));
        assert!(!bool::from(CookieConsentUrl("vmux://start/")));
        assert!(!bool::from(CookieConsentUrl("file:///tmp/notes.md")));
        assert!(!bool::from(CookieConsentUrl("about:blank")));
        assert!(!bool::from(CookieConsentUrl(
            "https://billing.stripe.com/p/login"
        )));
    }

    #[test]
    fn auto_reject_script_only_clicks_reject_or_essential_handlers() {
        assert!(AUTO_REJECT_COOKIE_BANNERS_JS.contains("#onetrust-reject-all-handler"));
        assert!(AUTO_REJECT_COOKIE_BANNERS_JS.contains("consent.youtube."));
        assert!(AUTO_REJECT_COOKIE_BANNERS_JS.contains("tout refuser"));
        assert!(!AUTO_REJECT_COOKIE_BANNERS_JS.contains("accept all"));
    }
}
