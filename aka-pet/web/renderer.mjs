import { mountCustomImage } from './custom_image.mjs';
import { mount as dafeiyu } from './dafeiyu.mjs';
import { loadLive2DFromPayload } from './live2d.mjs';

async function resolveMount(mode) {
  if (typeof mode === 'string' && mode.startsWith('custom:')) {
    const id = mode.slice('custom:'.length);
    try {
      const invoke = window.__TAURI__?.core?.invoke;
      if (!invoke) throw new Error('tauri unavailable');
      const payload = await invoke('load_custom_figure', { id });
      if (payload?.kind === 'image' && payload.dataUrl) {
        return { mode, mount: mountCustomImage(payload.dataUrl) };
      }
      if (payload?.kind === 'live2d' && payload.rigMeta && payload.rigBinB64 && payload.atlasDataUrl) {
        const mount = await loadLive2DFromPayload(payload);
        return { mode, mount };
      }
      throw new Error('unsupported custom figure');
    } catch (error) {
      console.warn('Custom figure unavailable, falling back to dafeiyu', error);
    }
  }
  return { mode: 'dafeiyu', mount: dafeiyu };
}

export async function desktopRenderer(container, initialMode = 'dafeiyu') {
  const first = await resolveMount(initialMode);
  const firstSkin = await first.mount(container);
  const renderer = createRenderer(container, () => firstSkin);
  let activeMode = first.mode;
  let switchSeq = 0;

  return {
    draw(pose) { renderer.draw(pose); },
    hit(element) { return renderer.hit(element); },
    supportsPose(name){return renderer.supportsPose(name);},
    get animating(){return renderer.animating ?? false;},
    get observedPose(){return renderer.observedPose;},
    get perform() { return renderer.perform; },
    get setListening() { return renderer.setListening; },
    get setActivity() { return renderer.setActivity; },
    get setLocomotion() { return renderer.setLocomotion; },
    get setRagdoll() { return renderer.setRagdoll; },
    get setDragVelocity() { return renderer.setDragVelocity; },
    get figureMode() { return activeMode; },
    async setFigure(nextMode) {
      const isCustom = typeof nextMode === 'string' && nextMode.startsWith('custom:') && nextMode.length > 7;
      const normalized = isCustom ? nextMode : 'dafeiyu';
      if (normalized === activeMode) return activeMode;
      const seq = ++switchSeq;
      let resolved = await resolveMount(normalized);
      if (seq !== switchSeq) return activeMode;
      if (resolved.mode === activeMode) return activeMode;
      let mounted;
      try {
        mounted = await resolved.mount(container);
      } catch (error) {
        if (seq !== switchSeq) return activeMode;
        console.warn('Figure rendering failed', error);
        resolved = await resolveMount('dafeiyu');
        mounted = resolved.mount(container);
      }
      if (seq !== switchSeq) {
        mounted.destroy();
        return activeMode;
      }
      renderer.replace(() => mounted);
      activeMode = resolved.mode;
      return activeMode;
    },
    destroy() { renderer.destroy(); },
    replace(next) { renderer.replace(next); },
  };
}

// A skin owns its art, hit regions and bone mapping. Shared channels live in motion.mjs.
export function createRenderer(container, mount) {
  let skin = mount(container);
  return {
    draw(pose) { skin.draw(pose); },
    hit(element) { return skin.hit(element); },
    supportsPose(name){return skin.supportsPose?.(name)??false;},
    get animating(){return skin.animating ?? false;},
    get observedPose(){return skin.observedPose;},
    get perform() { return skin.perform; },
    get setListening() { return skin.setListening; },
    get setActivity() { return skin.setActivity; },
    get setLocomotion() { return skin.setLocomotion; },
    get setRagdoll() { return skin.setRagdoll; },
    get setDragVelocity() { return skin.setDragVelocity; },
    destroy() { skin.destroy(); },
    replace(next) {
      skin.destroy();
      skin = next(container);
    },
  };
}
