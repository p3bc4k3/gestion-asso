// À mettre sur le site du club, avec le cadre (iframe) du formulaire : ajuste la hauteur et remonte au bon endroit.
(() => {
  'use strict';
  const ici = new URL(document.currentScript.src).origin;
  addEventListener('message', e => {
    const m = e.data?.gestionAsso;
    if (!m || e.origin !== ici) return;
    const cadre = [...document.querySelectorAll('iframe')].find(c => c.contentWindow === e.source);
    if (!cadre) return;
    if (m.hauteur > 0 && m.hauteur < 30000) cadre.style.height = Math.ceil(m.hauteur) + 'px';
    if (m.voir >= 0) scrollTo({ top: Math.max(0, cadre.getBoundingClientRect().top + scrollY + m.voir - 100), behavior: 'smooth' });
  });
})();
