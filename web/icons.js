// Centralized 16x16 stroke SVG icon system (stroke="currentColor", stroke-width="1.45")
const SVG_ATTRS = 'width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"';

export const ICONS = {
  copy: `<svg ${SVG_ATTRS}><rect x="5.2" y="5.2" width="8.3" height="8.3" rx="1.5"/><path d="M3.5 10.8H3a1.5 1.5 0 0 1-1.5-1.5V3A1.5 1.5 0 0 1 3 1.5h6.3A1.5 1.5 0 0 1 10.8 3v.5"/></svg>`,
  check: `<svg ${SVG_ATTRS}><path d="M3.2 8.4 6.5 11.6 12.8 4.6"/></svg>`,
  edit: `<svg ${SVG_ATTRS}><path d="M11.2 2.4a1.6 1.6 0 0 1 2.3 2.3L5.6 12.6l-3.1.8.8-3.1 7.9-7.9Z"/></svg>`,
  retry: `<svg ${SVG_ATTRS}><path d="M13.2 8a5.2 5.2 0 1 1-1.5-3.7M13.2 2.6v2.7h-2.7"/></svg>`,
  close: `<svg ${SVG_ATTRS}><path d="M4 4l8 8M12 4l-8 8"/></svg>`,
  plus: `<svg ${SVG_ATTRS}><path d="M8 3.2v9.6M3.2 8h9.6"/></svg>`,
  chevronRight: `<svg ${SVG_ATTRS}><path d="M6 3.5 10.5 8 6 12.5"/></svg>`,
  chevronDown: `<svg ${SVG_ATTRS}><path d="M3.5 6 8 10.5 12.5 6"/></svg>`,
  terminal: `<svg ${SVG_ATTRS}><rect x="1.8" y="2.8" width="12.4" height="10.4" rx="1.7"/><path d="M4.5 6.2 6.8 8 4.5 9.8M8.2 9.8h3.2"/></svg>`,
  search: `<svg ${SVG_ATTRS}><circle cx="7.2" cy="7.2" r="4.5"/><path d="m10.7 10.7 3 3"/></svg>`,
  folder: `<svg ${SVG_ATTRS}><path d="M2 4.2A1.5 1.5 0 0 1 3.5 2.7h2.7l1.4 1.6h4.9A1.5 1.5 0 0 1 14 5.8v6a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.8v-7.6Z"/></svg>`,
  file: `<svg ${SVG_ATTRS}><path d="M3.5 2h6l3 3v9h-9V2Z"/><path d="M9.5 2v3h3"/></svg>`,
  diff: `<svg ${SVG_ATTRS}><path d="M5.5 3.5v4M3.5 5.5h4M3.5 11.5h4M9.5 4.5h3M9.5 8h3M9.5 11.5h3"/></svg>`,
  wrap: `<svg ${SVG_ATTRS}><path d="M2.5 4.5h11M2.5 8h8.2a2 2 0 1 1 0 4H8.5m0 0 1.6-1.5M8.5 12l1.6 1.5M2.5 12h3"/></svg>`,
  arrowDown: `<svg ${SVG_ATTRS}><path d="M8 3v10M4.5 9.5 8 13l3.5-3.5"/></svg>`,
  undo: `<svg ${SVG_ATTRS}><path d="M4.5 6.5H10a3.5 3.5 0 1 1 0 7H7.5M4.5 6.5 7 4M4.5 6.5 7 9"/></svg>`,
  command: `<svg ${SVG_ATTRS}><path d="M5.5 5.5a1.8 1.8 0 1 1 1.8-1.8v8.6a1.8 1.8 0 1 1-1.8-1.8h5a1.8 1.8 0 1 1-1.8 1.8V3.7a1.8 1.8 0 1 1 1.8 1.8h-5Z"/></svg>`,
  spinner: `<svg class="icon-spin" ${SVG_ATTRS}><path d="M8 2.2a5.8 5.8 0 1 1-4.6 2.3"/></svg>`,
};

export function iconHtml(name, extraClass = "") {
  const svg = ICONS[name] || ICONS.file;
  if (!extraClass) return svg;
  return svg.replace("<svg ", `<svg class="${extraClass}" `);
}
