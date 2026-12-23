// One icon system: 24x24, 1.6px strokes, round caps. No emoji anywhere.
const P = {
  overview: '<rect x="3.5" y="3.5" width="7" height="7" rx="2"/><rect x="13.5" y="3.5" width="7" height="7" rx="2"/><rect x="3.5" y="13.5" width="7" height="7" rx="2"/><rect x="13.5" y="13.5" width="7" height="7" rx="2"/>',
  analytics: '<path d="M4 19V5"/><path d="M4 19h16"/><path d="M8.5 16v-4"/><path d="M12.5 16V8"/><path d="M16.5 16v-6"/>',
  sessions: '<path d="M4 7h16"/><path d="M4 12h16"/><path d="M4 17h9"/><circle cx="18.5" cy="17" r="1.6"/>',
  calendar: '<rect x="3.5" y="5" width="17" height="15.5" rx="2.6"/><path d="M8 3.2v3.6M16 3.2v3.6M3.5 10h17"/><path d="M7.8 14h.01M12 14h.01M16.2 14h.01M7.8 17.4h.01M12 17.4h.01"/>',
  models: '<rect x="7" y="7" width="10" height="10" rx="2.5"/><path d="M10 3.5v3.1M14 3.5v3.1M10 17.4v3.1M14 17.4v3.1M3.5 10h3.1M3.5 14h3.1M17.4 10h3.1M17.4 14h3.1"/>',
  projects: '<path d="M3.5 7.5a2 2 0 0 1 2-2h3.2l1.8 2h6a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2z"/>',
  agents: '<path d="M12 3.5l2.3 4.8 5.2.7-3.8 3.6 1 5.2-4.7-2.5-4.7 2.5 1-5.2L4.5 9l5.2-.7z"/>',
  detection: '<path d="M4 11.5a7.5 7.5 0 0 1 7.5-7.5"/><path d="M7.2 11.5a4.3 4.3 0 0 1 4.3-4.3"/><circle cx="11.6" cy="11.6" r="1.5"/><path d="M15.5 15.5l4.8 4.8"/>',
  rank: '<path d="M8 4h8v4.2a4 4 0 0 1-8 0z"/><path d="M8 5.2H5.6a2.4 2.4 0 0 0 2.5 2.9"/><path d="M16 5.2h2.4a2.4 2.4 0 0 1-2.5 2.9"/><path d="M12 12.2v3.6"/><path d="M9.6 20.5l.5-4.7h3.8l.5 4.7z"/>',
  video: '<rect x="3.2" y="6.2" width="11.6" height="11.6" rx="2.4"/><path d="M14.8 10.4l5.9-3v9.2l-5.9-3z"/>',
  settings: '<circle cx="12" cy="12" r="3.1"/><path d="M12 2.8v2.3M12 18.9v2.3M2.8 12h2.3M18.9 12h2.3M5.1 5.1l1.6 1.6M17.3 17.3l1.6 1.6M18.9 5.1l-1.6 1.6M6.7 17.3l-1.6 1.6"/>',
  search: '<circle cx="11" cy="11" r="6.3"/><path d="M15.6 15.6l4.1 4.1"/>',
  refresh: '<path d="M4.2 11.8a7.8 7.8 0 0 1 13.3-5.4l2.2 2.1"/><path d="M19.9 4.2v4.4h-4.4"/><path d="M19.8 12.2a7.8 7.8 0 0 1-13.3 5.4l-2.2-2.1"/><path d="M4.1 19.8v-4.4h4.4"/>',
  chevron: '<path d="M9.5 6.5l5.5 5.5-5.5 5.5"/>',
  x: '<path d="M6.2 6.2l11.6 11.6M17.8 6.2L6.2 17.8"/>',
  check: '<path d="M4.5 12.5l4.8 4.8L19.5 6.8"/>',
  warning: '<path d="M12 4.2l8.2 14.3H3.8z"/><path d="M12 9.6v4.2"/><circle cx="12" cy="16.4" r="0.9" fill="currentColor" stroke="none"/>',
  clock: '<circle cx="12" cy="12" r="8"/><path d="M12 7.6V12l3 1.9"/>',
  folder: '<path d="M3.5 7.5a2 2 0 0 1 2-2h3.2l1.8 2h6a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-11a2 2 0 0 1-2-2z"/><path d="M3.5 10.5h17"/>',
  external: '<path d="M10 5.5H6.5a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V14"/><path d="M14 4h6v6"/><path d="M20 4l-8.5 8.5"/>',
  download: '<path d="M12 4.2v10.4"/><path d="M8 11l4 4 4-4"/><path d="M4.5 18.4h15"/>',
  activity: '<path d="M3.2 12h3.6l2.4-6 4 12 2.4-6h5.2"/>',
  cost: '<circle cx="12" cy="12" r="8"/><path d="M12 7.4v9.2"/><path d="M14.4 9.6c-.5-.8-1.4-1.2-2.4-1.2-1.4 0-2.4.7-2.4 1.7s.9 1.5 2.4 1.8 2.4.8 2.4 1.8-1 1.7-2.4 1.7c-1.1 0-2-.5-2.5-1.3"/>',
  database: '<ellipse cx="12" cy="6.4" rx="7.2" ry="2.8"/><path d="M4.8 6.4v11.2c0 1.5 3.2 2.8 7.2 2.8s7.2-1.3 7.2-2.8V6.4"/><path d="M4.8 12c0 1.5 3.2 2.8 7.2 2.8s7.2-1.3 7.2-2.8"/>',
  shield: '<path d="M12 3.2l7.2 2.9v5.7c0 4.2-2.9 7.6-7.2 9-4.3-1.4-7.2-4.8-7.2-9V6.1z"/>',
  play: '<path d="M8.5 5.5l10 6.5-10 6.5z"/>',
  spark: '<path d="M12 3.2l1.9 5.1 5.1 1.9-5.1 1.9L12 17.2l-1.9-5.1L5 10.2l5.1-1.9z"/><path d="M18.4 15.8l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z"/>',
  cpu: '<rect x="5.5" y="5.5" width="13" height="13" rx="3"/><rect x="9.5" y="9.5" width="5" height="5" rx="1.2"/>',
  arrowUp: '<path d="M12 19V5"/><path d="M6.5 10.5L12 5l5.5 5.5"/>',
  arrowDown: '<path d="M12 5v14"/><path d="M17.5 13.5L12 19l-5.5-5.5"/>',
  filter: '<path d="M4 6.5h16"/><path d="M7 12h10"/><path d="M10 17.5h4"/>',
  widgets: '<rect x="3.5" y="3.5" width="10" height="10" rx="2.6"/><rect x="15.5" y="3.5" width="5" height="5" rx="1.5"/><rect x="3.5" y="15.5" width="5" height="5" rx="1.5"/><rect x="15.5" y="15.5" width="5" height="5" rx="1.5"/>',
  move: '<path d="M12 4v16M4 12h16"/><path d="M9 7l3-3 3 3M9 17l3 3 3-3M7 9l-3 3 3 3M17 9l3 3-3 3"/>',
  // agent glyphs
  cube: '<path d="M12 3.2l7.2 4v9.6l-7.2 4-7.2-4V7.2z"/><path d="M4.8 7.2l7.2 4 7.2-4"/><path d="M12 11.2v9.6"/>',
  asterisk: '<path d="M12 4v16"/><path d="M5.1 8l13.8 8"/><path d="M18.9 8L5.1 16"/>',
  octa: '<path d="M12 3l6.8 9-6.8 9-6.8-9z"/><path d="M5.2 12h13.6"/>',
  sphere: '<circle cx="12" cy="12" r="8"/><path d="M4 12h16"/><path d="M12 4c3.1 3.2 3.1 12.8 0 16"/><path d="M12 4c-3.1 3.2-3.1 12.8 0 16"/>',
  helix: '<path d="M9 3.2c0 5.6 6 5.6 6 11.6s-6 6-6 6"/><path d="M15 3.2c0 5.6-6 5.6-6 11.6s6 6 6 6"/>',
  torus: '<ellipse cx="12" cy="12" rx="8.2" ry="5.2"/><ellipse cx="12" cy="12" rx="3.1" ry="1.8"/>',
  diamond: '<path d="M12 3l9 9-9 9-9-9z"/><path d="M12 3v18M3 12h18"/>',
  pyramid: '<path d="M12 3l7.8 17H4.2z"/><path d="M12 3v17"/><path d="M4.2 20l7.8-6.2 7.8 6.2"/>',
  windowMin: '<path d="M4 12h16"/>',
  windowMax: '<rect x="3.5" y="3.5" width="17" height="17" rx="2.2"/>',
  windowRestore: '<rect x="3.5" y="7.5" width="13" height="13" rx="2"/><path d="M7.5 7.5V5.5a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-2"/>',
  windowClose: '<path d="M6 6l12 12M18 6L6 18"/>',
};

export function icon(name, size = 18, cls = "") {
  const body = P[name] || P.cube;
  return `<svg viewBox="0 0 24 24" width="${size}" height="${size}" fill="none" stroke="currentColor"
    stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
    ${cls ? `class="${cls}"` : ""}>${body}</svg>`;
}

export function agentIcon(glyph, size = 18) {
  return icon(P[glyph] ? glyph : "cube", size);
}
