'use strict';
// Chargé avant l'affichage, pour ne pas montrer un instant le mauvais thème. Sans choix : celui de l'appareil.
function theme() {
  let t = '';
  try { t = localStorage.getItem('theme') || ''; } catch {}
  if (t !== 'light' && t !== 'dark') t = '';
  // Dans la page du club : toujours clair, pour aller avec le site autour.
  if (window.self !== window.top) { t = 'light'; document.documentElement.dataset.integre = ''; }
  if (t) document.documentElement.dataset.theme = t; else delete document.documentElement.dataset.theme;
  for (const c of document.querySelectorAll('[data-choix-theme]')) c.checked = c.value === t;
}
theme();
for (const e of ['DOMContentLoaded', 'pageshow', 'storage']) addEventListener(e, theme);
document.addEventListener('change', e => {
  if (!e.target.matches('[data-choix-theme]')) return;
  try { localStorage.setItem('theme', e.target.value); } catch {}
  theme();
});
