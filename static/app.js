'use strict';
const dlg = () => document.getElementById('dlg');
const sansAccent = t => t.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[’'-]/g, ' ');
let minuteur;
function dire(t) {
  const e = document.getElementById('toast');
  if (!e) return;
  if (t) e.textContent = t;
  e.classList.add('on');
  clearTimeout(minuteur);
  minuteur = setTimeout(() => e.classList.remove('on'), 2600);
}

// Message après enregistrement : l'afficher puis l'ôter de l'adresse.
if (document.querySelector('#toast.on')) {
  dire();
  const u = new URL(location.href);
  u.searchParams.delete('m');
  history.replaceState(null, '', u);
}

// Une feuille chargée dans la boîte de dialogue s'ouvre toute seule.
document.addEventListener('htmx:afterSwap', e => {
  if (e.detail.target.id === 'dlg' && dlg().innerHTML.trim() && !dlg().open) dlg().showModal();
  if (e.detail.target.id === 'dlg') dlg().querySelector('[role=alert]')?.scrollIntoView({ block: 'center' });
});
document.addEventListener('htmx:responseError', e => dire(e.detail.xhr.status === 403 ? 'Votre compte ne permet pas cette action' : 'Une erreur est survenue. Rien n\'a été enregistré.'));
document.addEventListener('htmx:sendError', () => dire('Pas de connexion. Rien n\'a été enregistré.'));
// Double clic : le bouton se désactive pendant l'envoi.
document.addEventListener('htmx:beforeRequest', e => { if (e.detail.elt.id === 'fm') e.detail.elt.querySelector('button.p')?.setAttribute('disabled', ''); });
document.addEventListener('htmx:afterRequest', e => { if (e.detail.elt.id === 'fm' && !e.detail.xhr.getResponseHeader('hx-redirect')) e.detail.elt.querySelector('button.p')?.removeAttribute('disabled'); });

function compter() {
  const f = document.getElementById('lot');
  if (!f) return;
  const c = [...f.querySelectorAll('[name=ids]:checked')], caches = c.filter(x => x.closest('[hidden]')).length, n = c.length, mot = f.dataset.mot || 'personne', un = f.dataset.mot === 'chèque' ? 'un' : 'une', somme = c.reduce((t, x) => t + +(x.dataset.centimes || 0), 0), go = document.getElementById('go');
  document.getElementById('coches').textContent = n ? `, ${n} coché${mot === 'chèque' || mot === 'personne' ? '' : 'e'}${n > 1 ? 's' : ''}${caches ? `, dont ${caches} hors recherche` : ''}` : '';
  if (go) { go.disabled = !n; go.textContent = n ? somme ? `Déposer ${n} ${mot}${n > 1 ? 's' : ''}, ${(somme / 100).toLocaleString('fr-FR', { style: 'currency', currency: 'EUR' })}` : `Continuer avec ${n} ${mot}${n > 1 ? 's' : ''}` : `Cochez au moins ${un} ${mot}`; }
  const vus = [...f.querySelectorAll('[data-texte]:not([hidden]) [name=ids]')], tout = f.querySelector('[data-tout]');
  if (tout) tout.textContent = vus.length && vus.every(x => x.checked) ? 'Tout décocher' : 'Tout cocher';
}
document.addEventListener('input', e => {
  const cible = e.target.dataset.chercher;
  if (cible) {
    const mots = sansAccent(e.target.value).split(/\s+/), l = document.querySelector(cible), lignes = [...l.querySelectorAll('[data-texte]')];
    for (const x of lignes) x.hidden = !mots.every(m => x.dataset.texte.includes(m));
    for (const g of l.querySelectorAll('section')) g.hidden = !g.querySelector('[data-texte]:not([hidden])');
    const vide = l.querySelector('.empty');
    if (vide) { vide.hidden = lignes.some(x => !x.hidden); if (lignes.length) vide.textContent = 'Personne à ce nom'; }
  }
  compter();
});
document.addEventListener('click', e => {
  const t = e.target;
  if (t.closest('[data-fermer]') || t === dlg()) dlg().close();
  const tout = t.closest('[data-tout]');
  if (tout) {
    const l = [...document.querySelectorAll(tout.dataset.tout + ' [data-texte]:not([hidden]) [name=ids]')], v = !l.every(x => x.checked);
    for (const x of l) x.checked = v;
    compter();
  }
  const copie = t.closest('[data-copier]');
  if (copie) {
    const c = document.querySelector(copie.dataset.copier);
    c.select();
    navigator.clipboard?.writeText(c.value).then(() => { copie.textContent = 'Lien copié'; }, () => {});
  }
  for (const m of document.querySelectorAll('details.mn[open]')) if (!m.contains(t)) m.open = false;
});
document.addEventListener('keydown', e => { if (e.key === 'Escape') for (const m of document.querySelectorAll('details.mn[open]')) m.open = false; });
// Des cases peuvent être déjà cochées à l'ouverture, ou restaurées au retour sur la page.
compter();
addEventListener('pageshow', compter);

// Détail d'un graphique au survol, au toucher ou au clavier.
function montrer(e) {
  const b = document.getElementById('bulle'), c = e.target.closest?.('[data-bulle]');
  if (!b) return;
  // Une boîte de dialogue ouverte passe devant tout : la bulle doit être dedans.
  const hote = c?.closest('dialog') || document.querySelector('.stats');
  if (b.parentNode !== hote) hote.append(b);
  b.hidden = !c;
  if (!c) return;
  b.textContent = c.dataset.bulle;
  const r = c.getBoundingClientRect(), l = b.offsetWidth, h = b.offsetHeight;
  const x = e.clientX ?? r.left + r.width / 2, y = c.classList.contains('vise') ? r.top : Math.min(r.top, e.clientY ?? r.top);
  b.style.left = Math.max(8, Math.min(innerWidth - l - 8, x - l / 2)) + 'px';
  b.style.top = (y - h - 10 > 8 ? y - h - 10 : r.bottom + 10) + 'px';
}
for (const t of ['pointermove', 'pointerdown', 'focusin']) document.addEventListener(t, montrer);
document.addEventListener('scroll', () => { const b = document.getElementById('bulle'); if (b) b.hidden = true; }, true);
