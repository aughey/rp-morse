// Trunk initializes the Rust/WASM module before dispatching this event.
function start() {
  const $ = id => document.getElementById(id);
  const sim = new window.wasmBindings.Simulator();
  const context = $('screen').getContext('2d');
  const keys = new Set();
  const pointers = new Map();
  let audio, gain;
  let messages = ['', '', '', ''];
  const report = message => { $('status').textContent = String(message); };
  try {
    const stored = JSON.parse(localStorage.getItem('rp-morse-memories'));
    if (Array.isArray(stored) && stored.length === 4) {
      stored.forEach((text, slot) => {
        if (typeof text === 'string') messages[slot] = sim.store(slot, text);
      });
    }
  } catch { report('Browser storage unavailable or invalid. You can still practice.'); }
  sim.store(0, messages[0]);
  $('message').value = messages[0];

  function soundReady() {
    if (!$('sound').checked) return;
    if (!audio) {
      audio = new AudioContext();
      gain = audio.createGain();
      gain.gain.value = 0;
      const oscillator = audio.createOscillator();
      oscillator.frequency.value = 600;
      oscillator.connect(gain).connect(audio.destination);
      oscillator.start();
    }
    audio.resume();
  }
  function silence() {
    if (gain) gain.gain.setTargetAtTime(0, audio.currentTime, 0.003);
  }
  function release() {
    keys.clear(); pointers.clear(); sim.stop(); silence();
  }
  function mask() {
    let result = 0;
    for (const bit of keys) result |= bit;
    for (const bit of pointers.values()) result |= bit;
    return result;
  }
  for (const [id, bit] of [['dit', 1], ['dah', 2]]) {
    $(id).addEventListener('pointerdown', event => {
      event.preventDefault(); soundReady();
      $(id).setPointerCapture(event.pointerId);
      pointers.set(event.pointerId, bit);
      sim.advance(1, mask());
    });
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
      $(id).addEventListener(type, event => pointers.delete(event.pointerId));
    }
  }
  window.addEventListener('keydown', event => {
    if (event.key === 'Escape') { release(); return; }
    if (['INPUT', 'SELECT', 'TEXTAREA'].includes(event.target.tagName)) return;
    const bit = { ArrowLeft: 1, ArrowRight: 2 }[event.key];
    if (bit) { event.preventDefault(); soundReady(); keys.add(bit); sim.advance(1, mask()); }
  });
  window.addEventListener('keyup', event => {
    const bit = { ArrowLeft: 1, ArrowRight: 2 }[event.key];
    if (bit) { keys.delete(bit); }
  });
  window.addEventListener('blur', release);
  document.addEventListener('visibilitychange', () => { if (document.hidden) release(); });
  $('sound').addEventListener('change', () => { soundReady(); if (!$('sound').checked) silence(); });
  for (const id of ['speed', 'mode']) $(id).addEventListener('change', () => {
    try { sim.configure(Number($('speed').value), $('mode').value === 'a'); report('Settings applied.'); }
    catch (error) { report(error); $('speed').value = speed; $('mode').value = mode; return; }
    speed = sim.speed(); mode = $('mode').value;
    $('spacing').value = sim.spacing_speed(); $('spacing').max = speed;
  });
  $('spacing').addEventListener('change', () => {
    try { sim.configure_spacing(Number($('spacing').value)); report('Farnsworth spacing applied.'); }
    catch (error) { report(error); }
    $('spacing').value = sim.spacing_speed();
    previousDisplay = '';
  });
  let speed = 20, mode = 'b';
  // The circular display uses the same radial slices and menus as the board.
  let screenPointer = null;
  $('screen').addEventListener('pointerdown', event => {
    if (screenPointer !== null) return;
    event.preventDefault(); soundReady();
    screenPointer = event.pointerId;
    $('screen').setPointerCapture(event.pointerId);
    const rect = $('screen').getBoundingClientRect();
    sim.touch(Math.floor((event.clientX - rect.left) * 240 / rect.width),
      Math.floor((event.clientY - rect.top) * 240 / rect.height));
    speed = sim.speed(); mode = sim.mode_a() ? 'a' : 'b';
    $('speed').value = speed; $('mode').value = mode;
    $('spacing').value = sim.spacing_speed(); $('spacing').max = speed;
    const slot = sim.selected_slot();
    if (Number($('slot').value) !== slot) {
      $('slot').value = slot; $('message').value = sim.memory(slot);
    }
    const updated = messages.map((_, index) => sim.memory(index));
    if (updated.some((text, index) => text !== messages[index])) {
      messages = updated;
      $('message').value = messages[slot];
      try { localStorage.setItem('rp-morse-memories', JSON.stringify(messages)); }
      catch { report('Memory saved for this session; browser storage is unavailable.'); }
    }
    if (sim.notice()) report(sim.notice());
    previousDisplay = '';
  });
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    $('screen').addEventListener(type, event => {
      if (screenPointer === event.pointerId) screenPointer = null;
    });
  }
  $('slot').addEventListener('change', () => { $('message').value = messages[Number($('slot').value)]; });
  $('save').addEventListener('click', () => {
    try {
      const slot = Number($('slot').value);
      messages[slot] = sim.store(slot, $('message').value);
      $('message').value = messages[slot];
      try { localStorage.setItem('rp-morse-memories', JSON.stringify(messages)); report('Memory saved in this browser.'); }
      catch { report('Memory saved for this session; browser storage is unavailable.'); }
    } catch (error) { report(error); }
  });
  $('play').addEventListener('click', () => {
    try { soundReady(); sim.play(Number($('slot').value)); report('Playing memory. Press a paddle or Stop to cancel.'); }
    catch (error) { report(error); }
  });
  $('stop').addEventListener('click', () => { release(); report('Stopped.'); });
  $('clear').addEventListener('click', () => { release(); sim.clear(); report('Decoded text cleared.'); });
  let previous = performance.now(), remainder = 0, previousDisplay = '';
  function frame(now) {
    // Pause across a hidden tab or a long stall; never replay a stale held paddle.
    const elapsed = now - previous;
    previous = now;
    if (document.hidden) { release(); remainder = 0; }
    else {
      if (elapsed > 250) { keys.clear(); pointers.clear(); }
      remainder += Math.min(elapsed, 100);
    }
    const milliseconds = Math.floor(remainder);
    remainder -= milliseconds;
    const paddles = mask();
    sim.advance(milliseconds, paddles);
    $('dit').dataset.down = String(Boolean(paddles & 1));
    $('dah').dataset.down = String(Boolean(paddles & 2));
    const mark = sim.mark();
    if (gain) gain.gain.setTargetAtTime(mark && $('sound').checked ? 0.08 : 0, audio.currentTime, 0.003);
    const decoded = sim.decoded(), pending = sim.pending();
    const display = `${paddles}|${mark}|${decoded}|${pending}|${speed}|${mode}|${$('slot').value}|${$('status').textContent}`;
    if (display !== previousDisplay) {
      context.putImageData(new ImageData(new Uint8ClampedArray(sim.pixels()), 240, 240), 0, 0);
      $('decoded').textContent = decoded || '—';
      $('pending').textContent = pending;
      previousDisplay = display;
    }
    requestAnimationFrame(frame);
  }
  report('Ready. Hold ← for dit and → for dah.');
  requestAnimationFrame(frame);
}
if (window.wasmBindings) start();
else window.addEventListener('TrunkApplicationStarted', start, { once: true });
