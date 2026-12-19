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
    const NAME_CAP = 200;
    const RAW_NODE_CAP = 6000;
    const MAX_WALK_DEPTH = 2048;
    const round = (value) => (Number.isFinite(value) ? Math.round(value) : 0);
    const nodes = [];

    const walk = (element, depth) => {
      if (!element || nodes.length >= RAW_NODE_CAP || depth >= MAX_WALK_DEPTH) {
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
      if (bounds[2] > 0 && bounds[3] > 0) {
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
          if (typeof element.hasAttribute === 'function' && element.hasAttribute(key)) {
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
      while (child && nodes.length < RAW_NODE_CAP) {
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
    });
  } catch (_) {
    return '{"url":"","title":"","nodes":[]}';
  }
})()
