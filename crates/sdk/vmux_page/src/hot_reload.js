(function(id, css) {
  var nodes = document.head.querySelectorAll('style[data-vmux-hot-reload]');
  var node = null;
  for (var i = 0; i < nodes.length; i++) {
    if (nodes[i].getAttribute('data-vmux-hot-reload') === id) {
      node = nodes[i];
      break;
    }
  }
  if (!node) {
    node = document.createElement('style');
    node.setAttribute('data-vmux-hot-reload', id);
    document.head.appendChild(node);
  }
  node.textContent = css;
})(__VMUX_HOT_RELOAD_ID__, __VMUX_HOT_RELOAD_CSS__);
