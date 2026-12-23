// Custom image / GIF desktop pet renderer with breathing, gaze tilt, drag trailing physics,
// locomotion bounce, ragdoll rotation, and sleep Z animation.
const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

export function mountCustomImage(dataUrl) {
  return container => {
    const stage = document.createElement('div');
    stage.className = 'custom-image';
    container.append(stage);

    const bodyWrap = document.createElement('div');
    bodyWrap.className = 'custom-image-body';
    stage.append(bodyWrap);

    const img = document.createElement('img');
    img.src = dataUrl;
    img.alt = '自定义形象';
    img.draggable = false;
    bodyWrap.append(img);

    const zOverlay = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    zOverlay.setAttribute('class', 'custom-image-fx');
    zOverlay.setAttribute('viewBox', '0 0 268 246');
    bodyWrap.append(zOverlay);

    const zones = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    zones.setAttribute('class', 'custom-image-zones');
    zones.setAttribute('viewBox', '0 0 100 100');
    zones.innerHTML = `
      <ellipse data-zone="ear" cx="50" cy="18" rx="34" ry="14" fill="transparent"/>
      <ellipse data-zone="head" cx="50" cy="40" rx="28" ry="20" fill="transparent"/>
      <ellipse data-zone="paw" cx="50" cy="72" rx="26" ry="12" fill="transparent"/>
      <ellipse data-zone="body" cx="50" cy="84" rx="26" ry="14" fill="transparent"/>
      <ellipse data-zone="tail" cx="24" cy="68" rx="14" ry="14" fill="transparent"/>
      <ellipse data-zone="tail" cx="76" cy="68" rx="14" ry="14" fill="transparent"/>
    `;
    stage.append(zones);

    let lastTime = 0;
    let playId = 0;
    let bounceT = 0;
    let locoGait = null;
    let locoFacing = -1;
    let ragdollAngle = 0;
    let dragVx = 0;
    let dragVy = 0;
    const dragTilt = { x: 0, v: 0 };

    let observed='unknown';
    return {
      supportsPose(name){return name==='stand'||name==='sleep';},
      get observedPose(){return observed;},
      perform(name, sleep) {
        if (name === 'sleep' || name === '睡觉') {
          sleep(true);
          return true;
        }
        bounceT = 0.6;
        return true;
      },
      setLocomotion(gait, facing) {
        locoGait = gait;
        if (facing === 1 || facing === -1) locoFacing = facing;
      },
      setRagdoll(angleDeg) {
        ragdollAngle = Number.isFinite(angleDeg) ? angleDeg : 0;
      },
      setDragVelocity(vx, vy) {
        dragVx = Number.isFinite(vx) ? vx : 0;
        dragVy = Number.isFinite(vy) ? vy : 0;
      },
      draw(pose) {
        observed=pose.held||locoGait?'busy':pose.asleep?'sleep':'stand';
        const t = pose.time ?? 0;
        const dt = clamp(lastTime ? t - lastTime : 1 / 60, 0.001, 0.06);
        lastTime = t;

        if (pose.playId !== playId) {
          playId = pose.playId;
          bounceT = 0.55;
        }
        if (bounceT > 0) bounceT = Math.max(0, bounceT - dt);

        const held = Boolean(pose.held);
        const asleep = Boolean(pose.asleep);
        const reduced = Boolean(pose.reduced);

        const targetTilt = held
          ? clamp(-dragVx * 0.025, -34, 34) + (reduced ? 0 : Math.sin(t * 6.8) * 2.2)
          : 0;
        dragTilt.v += ((targetTilt - dragTilt.x) * (held ? 48 : 36) - dragTilt.v * (held ? 6.4 : 7.5)) * dt;
        dragTilt.x = clamp(dragTilt.x + dragTilt.v * dt, -38, 38);

        const breath = reduced ? 0 : Math.sin(t * 2.2) * 0.016;
        const hop = bounceT > 0 ? Math.sin((bounceT / 0.55) * Math.PI) * 12 : 0;
        const walkBob = locoGait ? Math.abs(Math.sin(t * (locoGait === 'run' ? 14 : 9))) * (locoGait === 'run' ? 9 : 5) : 0;
        const walkTilt = locoGait ? Math.sin(t * (locoGait === 'run' ? 14 : 9)) * (locoGait === 'run' ? 6 : 3.5) : 0;
        const gazeTilt = held || asleep || reduced ? 0 : clamp((pose.lookX ?? 0) * 4, -5, 5);
        const stretch = held ? clamp(-dragVy * 0.00007, -0.06, 0.07) : 0;

        const flipX = locoFacing === 1 ? -1 : 1;
        const rot = dragTilt.x + ragdollAngle + walkTilt + gazeTilt;
        const ty = -(hop + walkBob);
        const sy = (1 + breath) * (1 + stretch);
        const sx = flipX * (1 - breath * 0.5) * (1 - stretch * 0.45);

        bodyWrap.style.transformOrigin = held ? '50% 18%' : '50% 82%';
        bodyWrap.style.transform = `translateY(${ty.toFixed(1)}px) rotate(${rot.toFixed(1)}deg) scale(${sx.toFixed(3)}, ${sy.toFixed(3)})`;
        img.style.filter = asleep ? 'brightness(0.82) saturate(0.85)' : '';

        if (asleep) {
          let s = '';
          for (let i = 0; i < 3; i++) {
            const ph = (t * 0.55 + i * 0.33) % 1;
            const zx = 176 + ph * 22;
            const zy = 88 - ph * 34;
            const a = Math.sin(ph * Math.PI);
            s += `<text x="${zx.toFixed(1)}" y="${zy.toFixed(1)}" font-size="${(11 + ph * 7).toFixed(1)}" font-weight="700" fill="#6ba8e5" stroke="#ffffff" stroke-width="1.6" paint-order="stroke" opacity="${a.toFixed(2)}">Z</text>`;
          }
          if (zOverlay.innerHTML !== s) zOverlay.innerHTML = s;
        } else if (zOverlay.innerHTML) {
          zOverlay.innerHTML = '';
        }
        zones.classList.toggle('resting', asleep);
      },
      hit(el) {
        return el?.closest?.('[data-zone]')?.dataset.zone ?? null;
      },
      destroy() {
        stage.remove();
      },
    };
  };
}
