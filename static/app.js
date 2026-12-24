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

// « Date, banque et numéros » reste ouvert quand la feuille se redessine.
document.addEventListener('htmx:beforeSwap', e => { if (e.detail.target.id === 'dlg') dlg().dataset.plus = dlg().open && dlg().querySelector('details.plus')?.open ? '1' : ''; });
// Une feuille chargée dans la boîte de dialogue s'ouvre toute seule.
document.addEventListener('htmx:afterSwap', e => {
  if (e.detail.target.id === 'dlg' && dlg().innerHTML.trim() && !dlg().open) dlg().showModal();
  if (e.detail.target.id === 'dlg' && dlg().dataset.plus) dlg().querySelector('details.plus')?.setAttribute('open', '');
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
    navigator.clipboard?.writeText(c.value).then(() => { copie.textContent = 'Copié'; }, () => {});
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

// Couleurs de la facture : la page interdit les styles en ligne, on les pose donc ici.
function colorer() {
  for (const f of document.querySelectorAll('.fac')) for (const n of ['c1', 'c2', 'c3']) f.style.setProperty('--' + n, f.dataset[n]);
}
colorer();
document.addEventListener('htmx:afterSwap', colorer);

// Logo et tampon : marges vides retirées et taille réduite avant l'envoi.
async function preparer(fichier) {
  const i = await createImageBitmap(fichier), t = document.createElement('canvas');
  let k = Math.min(1, 1100 / Math.max(i.width, i.height));
  t.width = Math.max(1, i.width * k | 0); t.height = Math.max(1, i.height * k | 0);
  const c = t.getContext('2d', { willReadFrequently: true });
  c.drawImage(i, 0, 0, t.width, t.height);
  const d = c.getImageData(0, 0, t.width, t.height).data;
  let g = t.width, h = t.height, r = -1, b = -1;
  for (let y = 0; y < t.height; y++) for (let x = 0; x < t.width; x++) {
    const p = (y * t.width + x) * 4;
    if (d[p + 3] > 12 && Math.min(d[p], d[p + 1], d[p + 2]) < 245) { g = Math.min(g, x); r = Math.max(r, x); h = Math.min(h, y); b = Math.max(b, y); }
  }
  if (r < 0) throw new Error('image vide');
  for (k = 1; ; k *= .8) {
    const s = document.createElement('canvas');
    s.width = Math.max(1, (r - g + 1) * k | 0); s.height = Math.max(1, (b - h + 1) * k | 0);
    s.getContext('2d').drawImage(t, g, h, r - g + 1, b - h + 1, 0, 0, s.width, s.height);
    const u = s.toDataURL('image/png');
    if (u.length < 650000 || s.width < 50) return u;
  }
}
function poser(n, valeur, vue) {
  const f = document.getElementById('fm'), a = f.querySelector(`[data-apercu=${n}]`);
  f.querySelector(`[data-valeur=${n}]`).value = valeur;
  a.hidden = f.querySelector(`[data-retirer=${n}]`).hidden = !vue;
  if (vue) a.src = vue;
}
document.addEventListener('change', async e => {
  const n = e.target.dataset?.image, f = e.target.files?.[0];
  if (!n || !f) return;
  try { const u = await preparer(f); poser(n, u, u); } catch { e.target.value = ''; dire('Cette image ne peut pas être lue. Essayez un PNG ou un JPEG.'); }
});
document.addEventListener('click', e => {
  const n = e.target.dataset?.retirer;
  if (n) { document.querySelector(`[data-image=${n}]`).value = ''; poser(n, 'retirer', ''); }
});
// Certificat : la photo est réduite sur l'appareil. Elle part plus vite, et sans le lieu de prise de vue.
document.addEventListener('change', async e => {
  const c = e.target, f = c.files?.[0];
  if (c.dataset?.photo === undefined) return;
  const nom = c.parentNode.querySelector('span'), b = c.form.querySelector('button.p');
  nom.textContent = f ? f.name : 'Photo ou PDF';
  if (!f) return;
  if (f.type.startsWith('image/')) {
    b.disabled = true;
    try {
      const i = await createImageBitmap(f), k = Math.min(1, 2000 / Math.max(i.width, i.height)), t = document.createElement('canvas');
      t.width = i.width * k | 0; t.height = i.height * k | 0;
      const x = t.getContext('2d');
      x.fillStyle = '#fff'; x.fillRect(0, 0, t.width, t.height); x.drawImage(i, 0, 0, t.width, t.height);
      const o = await new Promise(r => t.toBlob(r, 'image/jpeg', .82)), l = new DataTransfer();
      l.items.add(new File([o], 'photo.jpg', { type: 'image/jpeg' }));
      c.files = l.files;
    } catch { c.value = ''; nom.textContent = 'Photo illisible. Choisissez-en une autre, ou un PDF.'; }
    b.disabled = false;
  } else if (f.size > 8 * 1024 * 1024) { c.value = ''; nom.textContent = 'Fichier trop lourd (8 Mo au plus). Essayez une photo.'; }
});
// Formulaire d'inscription : retirer une personne ajoutée.
document.addEventListener('click', e => { if (e.target.closest?.('[data-retirer-membre]')) { e.target.closest('.membre').remove(); document.getElementById('fi')?.dispatchEvent(new Event('change', { bubbles: true })); } });
// Paiement : le montant se change librement, et la feuille dit ce qu'il restera.
document.addEventListener('focusin', e => { if (e.target.id === 'montant') e.target.select(); });
document.addEventListener('input', e => {
  if (e.target.id !== 'montant') return;
  const euros = c => (c / 100).toLocaleString('fr-FR', { minimumFractionDigits: c % 100 ? 2 : 0 }) + ' €';
  const t = e.target.value.replace(/\s/g, '').replace(',', '.'), c = /^\d+(\.\d{1,2})?$/.test(t) ? Math.round(t * 100) : 0, r = +e.target.dataset.reste;
  document.getElementById('payer').textContent = c ? 'Enregistrer ' + euros(c) : 'Enregistrer';
  document.getElementById('restera').textContent = c > r ? 'Plus que le reste à régler : ' + euros(r) : c ? 'Restera à régler : ' + euros(r - c) : 'Reste à régler : ' + euros(r);
});
// Quitter l'inscription : demander deux fois si quelque chose est écrit. Pas de boîte de dialogue : elle est bloquée dans une page intégrée.
document.addEventListener('click', e => {
  const a = e.target.closest?.('[data-quitter]');
  if (!a || a.dataset.sur !== undefined || ![...document.querySelectorAll('#fi input:not([type=hidden]):not([type=checkbox]), #fi textarea')].some(x => x.value)) return;
  e.preventDefault();
  const t = a.textContent;
  a.dataset.sur = ''; a.textContent = 'Tout sera perdu. Touchez encore pour quitter';
  setTimeout(() => { delete a.dataset.sur; a.textContent = t; }, 5000);
});
document.addEventListener('focusin', e => { if (e.target.dataset?.tout !== undefined) e.target.select(); });
// Page intégrée au site du club : dire sa hauteur, et où regarder après un envoi ou un changement de page.
if (window.self !== window.top) {
  const dire = m => parent.postMessage({ gestionAsso: m }, '*'), corps = document.querySelector('main');
  const voir = y => requestAnimationFrame(() => dire({ voir: y }));
  new ResizeObserver(() => dire({ hauteur: corps.offsetTop + corps.offsetHeight + 8 })).observe(corps);
  if (document.referrer.startsWith(location.origin + '/')) voir(0);
  document.addEventListener('htmx:afterSettle', e => {
    if (!['fi', 'depots'].includes(e.detail.elt?.id)) return;
    const m = document.querySelector('#' + e.detail.elt.id + ' .msg');
    voir(m ? m.getBoundingClientRect().top + scrollY : 0);
  });
}
