(() => {
  try {
    const SNAPSHOT_ATTRS = [
      'role',
      'aria-label',
      'aria-expanded',
      'aria-selected',
      'alt',
      'title',
      'placeholder',
      'type',
      'name',
      'href',
      'id',
      'tabindex',
      'disabled',
      'required',
      'checked',
    ];
    const SKIP_TAGS = new Set(['script', 'style', 'noscript', 'template']);
    const ELIGIBLE_TAGS = new Set([
      'a',
      'button',
      'input',
      'select',
      'textarea',
      'option',
      'summary',
      'label',
      'nav',
      'main',
      'header',
      'footer',
      'aside',
      'h1',
      'h2',
      'h3',
      'h4',
      'h5',
      'h6',
      'p',
      'li',
      'blockquote',
      'pre',
      'code',
      'article',
      'section',
      'td',
      'th',
      'dt',
      'dd',
      'figcaption',
    ]);
    const NAME_CAP = 200;
    const RAW_NODE_CAP = 6000;
    const MAX_WALK_DEPTH = 2048;
    const round = (value) => (Number.isFinite(value) ? Math.round(value) : 0);
    const hasAttr = (el, key) => typeof el.hasAttribute === 'function' && el.hasAttribute(key);
    const isEligible = (el, tag) =>
      ELIGIBLE_TAGS.has(tag) || hasAttr(el, 'role') || hasAttr(el, 'tabindex') || hasAttr(el, 'aria-label');
    const nodes = [];
    let truncated = false;

    const walk = (element, depth) => {
      if (!element || truncated) {
        return;
      }
      if (depth >= MAX_WALK_DEPTH) {
        truncated = true;
        return;
      }
      const tag = String(element.tagName || '').toLowerCase();
      if (!tag || SKIP_TAGS.has(tag)) {
        return;
      }
      const rect =
        typeof element.getBoundingClientRect === 'function'
          ? element.getBoundingClientRect()
          : null;
      const bounds = rect
        ? [round(rect.left), round(rect.top), round(rect.width), round(rect.height)]
        : [0, 0, 0, 0];
      const style = typeof getComputedStyle === 'function' ? getComputedStyle(element) : null;
      const visible = !style || (style.visibility !== 'hidden' && style.visibility !== 'collapse');
      if (bounds[2] > 0 && bounds[3] > 0 && visible && isEligible(element, tag)) {
        if (nodes.length >= RAW_NODE_CAP) {
          truncated = true;
          return;
        }
        const attrs = [];
        for (const key of SNAPSHOT_ATTRS) {
          if (key === 'checked' && tag === 'input') {
            if (Boolean(element.checked)) {
              attrs.push(['checked', '']);
            }
            continue;
          }
          if (key === 'disabled' && typeof element.disabled === 'boolean') {
            if (element.disabled) {
              attrs.push(['disabled', '']);
            }
            continue;
          }
          if (hasAttr(element, key)) {
            attrs.push([key, String(element.getAttribute(key) ?? '')]);
          }
        }
        const typeAttr =
          typeof element.getAttribute === 'function' ? element.getAttribute('type') : element.type;
        const isPassword =
          tag === 'input' && String(typeAttr || '').toLowerCase() === 'password';
        const value =
          isPassword
            ? ''
            : (tag === 'input' || tag === 'textarea' || tag === 'select') && element.value != null
              ? String(element.value)
              : '';
        const rawText =
          typeof element.innerText === 'string'
            ? element.innerText
            : String(element.textContent || '');
        const head = rawText.length > NAME_CAP * 2 ? rawText.slice(0, NAME_CAP * 2) : rawText;
        const text = Array.from(head).slice(0, NAME_CAP).join('');
        nodes.push({ tag, text, value, attrs, bounds });
      }
      let child = element.firstElementChild;
      while (child && !truncated) {
        walk(child, depth + 1);
        child = child.nextElementSibling;
      }
    };

    if (document.body) {
      walk(document.body, 0);
    }

    const docEl = document.documentElement;
    const width = round(window.innerWidth || 0);
    const height = round(window.innerHeight || 0);
    const viewport = {
      scrollX: round(window.scrollX ?? window.pageXOffset ?? 0),
      scrollY: round(window.scrollY ?? window.pageYOffset ?? 0),
      width,
      height,
      pageWidth: round(docEl?.scrollWidth ?? width),
      pageHeight: round(docEl?.scrollHeight ?? height),
    };

    return JSON.stringify({
      url: String(document.URL || (typeof location !== 'undefined' ? location.href : '') || ''),
      title: String(document.title || ''),
      nodes,
      viewport,
      truncated,
    });
  } catch (_) {
    return '';
  }
})()
