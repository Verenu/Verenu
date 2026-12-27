/**
 * A finger leaves `:hover` behind on whatever it tapped last, and some phones claim they can hover because
 * of their pen. This limits every `:hover` rule to pages that are not using the phone layout. `:where()`
 * adds no weight, so nothing changes on a desktop.
 */
const OFF_PHONE = ":hover:where(:root:not([data-phone='true']) *)";

export function limitHover(selector) {
  // Nothing may follow a pseudo-element, so `::-webkit-slider-thumb:hover` stays as it is.
  return selector.replace(/(::[\w-]+(?:\([^)]*\))?)?:hover(?![\w-])/g, (match, element) => (element ? match : OFF_PHONE));
}

export const touchHover = {
  postcssPlugin: 'verenu-touch-hover',
  Once(root) {
    root.walkRules(/:hover/, (rule) => { rule.selector = limitHover(rule.selector); });
  },
};
