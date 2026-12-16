const el = id => document.getElementById(id);
const cards = [
  [el('question').textContent, el('answer').textContent],
  ['Which Kubernetes metadata field protects against stale updates?', 'resourceVersion'],
  ['Which HTTP status code signals a conflict?', '409']
];
let index = 0;
function showCard(reveal) {
  el('counter').textContent = '0' + (index + 1) + ' / 03';
  el('question').textContent = cards[index][0];
  el('answer').textContent = cards[index][1];
  el('answer').hidden = !reveal;
  el('flip').textContent = reveal ? 'Hide answer' : 'Reveal answer';
}
el('flip').onclick = () => showCard(el('answer').hidden);
el('next').onclick = () => {
  index = (index + 1) % cards.length;
  showCard(false);
};
for (const height of [5,9,15,7,10,19,29,18,8,17,26,38,51,33,23,11,6,13,22,12,6,8,16,24,32,42,29,17,11,18,9,5,11,20,13,7,10,6,4]) {
  const bar = document.createElement('i');
  bar.style.height = height + 'px';
  el('wave').append(bar);
}
document.querySelectorAll('pre').forEach(pre => {
  const btn = document.createElement('button');
  btn.textContent = 'Copy';
  btn.setAttribute('aria-live','polite');
  const code = pre.querySelector('code');
  pre.append(btn);
  btn.onclick = async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      btn.textContent = 'Copied';
    } catch {
      const selection = window.getSelection();
      selection.selectAllChildren(code);
      btn.textContent = 'Selected';
    }
    setTimeout(() => btn.textContent = 'Copy', 2300);
  };
});
const links = [...document.querySelectorAll('#toc a')];
function position() {
  const active = links.filter(a => el(a.hash.slice(1)).getBoundingClientRect().top <= 148).pop() || links[0];
  for (const link of links) {
    link.classList.toggle('active', link === active);
    if (link === active) link.setAttribute('aria-current','location');
    else link.removeAttribute('aria-current');
  }
}
addEventListener('scroll', position, {passive:true});
position();
