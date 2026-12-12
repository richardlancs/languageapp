/**
 * "From sound to structure": the landing page's one 3D scene (plain three.js, lazy-loaded on
 * /welcome only). A spoken word ("think") is a satin ribbon shaped by an illustrative loudness
 * envelope. A listening ring sweeps along it and calms it; the ribbon parts into its four sounds,
 * which rise as ceramic blocks (/θ/ /ɪ/ /ŋ/ /k/); the first is marked "said /s/" and then clear;
 * finally the blocks stand up as the ClearSpeak mark.
 *
 * The story position comes from native scroll (`getStory`, 0..6, one unit per section); nothing
 * here touches scrolling. Text in the scene is decorative: the page's DOM says the same things.
 */
import {
  ACESFilmicToneMapping,
  AdditiveBlending,
  BufferAttribute,
  BufferGeometry,
  CanvasTexture,
  Color,
  DirectionalLight,
  DoubleSide,
  FogExp2,
  Group,
  HemisphereLight,
  Mesh,
  MeshBasicMaterial,
  MeshPhysicalMaterial,
  PerspectiveCamera,
  PlaneGeometry,
  PMREMGenerator,
  Points,
  Scene,
  ShaderMaterial,
  SRGBColorSpace,
  Sprite,
  SpriteMaterial,
  TorusGeometry,
  Vector3,
  WebGLRenderer,
  type Texture,
} from 'three';
import { RoundedBoxGeometry } from 'three/examples/jsm/geometries/RoundedBoxGeometry.js';
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js';

export interface SculptureOptions {
  /** The GL context was lost (GPU reset, too many contexts): show the poster again. */
  onLost?: () => void;
  canvas: HTMLCanvasElement;
  /** Story position: section index + progress through it (0..6). */
  getStory: () => number;
  reducedMotion: boolean;
  /** Small screens and weak devices: fewer particles, lower resolution. */
  lite: boolean;
  /** Called once the first frame is on screen (the poster can fade out). */
  onReady?: () => void;
}

export interface Sculpture {
  dispose: () => void;
}

const STAGE = new Color('#0B0D10');
const CERAMIC = new Color('#E6EAEF');
const OCHRE = new Color('#D29A2E');
const JADE = new Color('#2FA87A');
const SIGNAL = new Color('#7CC4FF');

/** Sound boundaries of the word, as fractions of its length: θ | ɪ | ŋ | k. */
const BOUNDS = [0, 0.22, 0.56, 0.8, 1];
const LABELS = ['/θ/', '/ɪ/', '/ŋ/', '/k/'];
/** The mark's bar heights (components/Mark.tsx MARK_SHAPE). */
const MARK = [0.42, 0.78, 1, 0.6];
const LEN = 6.4;

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
const smooth = (a: number, b: number, v: number) => {
  const x = clamp01((v - a) / (b - a));
  return x * x * (3 - 2 * x);
};
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

/** Illustrative loudness envelope of "think" (not a real recording): fricative, vowel, nasal, burst. */
function envelope(u: number): number {
  if (u < BOUNDS[1]) return 0.2 + 0.03 * Math.sin(u * 120); // noisy fricative, kept soft
  if (u < BOUNDS[2]) {
    const k = (u - BOUNDS[1]) / (BOUNDS[2] - BOUNDS[1]);
    return 0.35 + 0.6 * Math.sin(Math.PI * Math.min(1, k * 1.15)) ** 0.6;
  }
  if (u < BOUNDS[3]) {
    const k = (u - BOUNDS[2]) / (BOUNDS[3] - BOUNDS[2]);
    return 0.45 + 0.12 * Math.cos(k * Math.PI);
  }
  const k = (u - BOUNDS[3]) / (1 - BOUNDS[3]);
  return k < 0.45 ? 0.08 : 0.08 + 0.62 * Math.exp(-((k - 0.55) ** 2) / 0.012);
}
const segmentOf = (u: number) => (u < BOUNDS[1] ? 0 : u < BOUNDS[2] ? 1 : u < BOUNDS[3] ? 2 : 3);
const segCenter = (i: number) => ((BOUNDS[i] + BOUNDS[i + 1]) / 2 - 0.5) * LEN;
const segPeak = (i: number) => {
  let m = 0;
  for (let k = 0; k <= 20; k++) m = Math.max(m, envelope(lerp(BOUNDS[i], BOUNDS[i + 1], k / 20)));
  return m;
};

function labelTexture(text: string, color = '#EDF0F3', width = 256): CanvasTexture {
  const c = document.createElement('canvas');
  c.width = width;
  c.height = 96;
  const g = c.getContext('2d')!;
  g.fillStyle = color;
  g.font = '500 54px "JetBrains Mono", "Noto Sans", "Segoe UI", ui-monospace, monospace';
  g.textAlign = 'center';
  g.textBaseline = 'middle';
  g.fillText(text, width / 2, 50);
  const t = new CanvasTexture(c);
  t.colorSpace = SRGBColorSpace;
  t.anisotropy = 4;
  return t;
}

function shadowTexture(): CanvasTexture {
  const c = document.createElement('canvas');
  c.width = c.height = 128;
  const g = c.getContext('2d')!;
  const r = g.createRadialGradient(64, 64, 4, 64, 64, 64);
  r.addColorStop(0, 'rgba(0,0,0,0.55)');
  r.addColorStop(1, 'rgba(0,0,0,0)');
  g.fillStyle = r;
  g.fillRect(0, 0, 128, 128);
  return new CanvasTexture(c);
}

export function createSculpture({ canvas, getStory, reducedMotion, lite, onReady, onLost }: SculptureOptions): Sculpture {
  const renderer = new WebGLRenderer({ canvas, antialias: !lite, alpha: false, powerPreference: 'high-performance' });
  let dpr = Math.min(window.devicePixelRatio || 1, lite ? 1.5 : 1.75);
  renderer.setPixelRatio(dpr);
  renderer.toneMapping = ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.05;
  renderer.outputColorSpace = SRGBColorSpace;
  renderer.setClearColor(STAGE, 1);

  const scene = new Scene();
  scene.background = STAGE;
  scene.fog = new FogExp2(STAGE.getHex(), 0.055);
  const pmrem = new PMREMGenerator(renderer);
  const room = new RoomEnvironment();
  const env = pmrem.fromScene(room, 0.04).texture;
  scene.environment = env;
  scene.environmentIntensity = 0.55;

  const camera = new PerspectiveCamera(34, 1, 0.1, 60);

  // Studio light: warm key, cool rim from behind (the brand's Signal), soft sky/ground fill.
  const key = new DirectionalLight('#FFF4E8', 2.4);
  key.position.set(3, 5, 4);
  const rim = new DirectionalLight(SIGNAL, 3.2);
  rim.position.set(-4, 2.5, -5);
  const fill = new HemisphereLight('#B9C7D6', '#0B0D10', 0.45);
  scene.add(key, rim, fill);

  const world = new Group();
  scene.add(world);

  // ---- Ribbon ----
  const COLS = lite ? 180 : 320;
  const ribbonGeo = new PlaneGeometry(1, 1, COLS, 1);
  const ribbonPos = ribbonGeo.attributes.position as BufferAttribute;
  const ribbonMat = new MeshPhysicalMaterial({
    color: '#C9D3DE',
    roughness: 0.32,
    metalness: 0.35,
    clearcoat: 1,
    clearcoatRoughness: 0.2,
    iridescence: 0.35,
    iridescenceIOR: 1.25,
    side: DoubleSide,
    transparent: true,
  });
  const ribbon = new Mesh(ribbonGeo, ribbonMat);
  world.add(ribbon);

  // ---- Listening ring (sweeps along the word) ----
  const ringMat = new MeshBasicMaterial({ color: SIGNAL, transparent: true, opacity: 0 });
  const ring = new Mesh(new TorusGeometry(1.45, 0.009, 8, 160), ringMat);
  ring.rotation.y = Math.PI / 2;
  const scanMat = new MeshBasicMaterial({ color: SIGNAL, transparent: true, opacity: 0, blending: AdditiveBlending, depthWrite: false, side: DoubleSide });
  const scan = new Mesh(new PlaneGeometry(0.02, 2.6), scanMat);
  scan.rotation.y = Math.PI / 2;
  const ringGroup = new Group();
  ringGroup.add(ring, scan);
  world.add(ringGroup);

  // ---- Blocks: one per sound ----
  const blockGeo = new RoundedBoxGeometry(0.78, 1, 0.78, 5, 0.11);
  const shadowTex = shadowTexture();
  const blocks = LABELS.map((label, i) => {
    const mat = new MeshPhysicalMaterial({ color: CERAMIC.clone(), roughness: 0.26, metalness: 0.05, clearcoat: 1, clearcoatRoughness: 0.12, sheen: 0.3, sheenColor: new Color('#9FB4C9'), emissive: new Color('#000000') });
    const mesh = new Mesh(blockGeo, mat);
    const labelTex = labelTexture(label);
    const sprite = new Sprite(new SpriteMaterial({ map: labelTex, transparent: true, opacity: 0, depthWrite: false }));
    sprite.scale.set(0.9, 0.34, 1);
    const shadow = new Mesh(new PlaneGeometry(1.5, 1.5), new MeshBasicMaterial({ map: shadowTex, transparent: true, opacity: 0, depthWrite: false }));
    shadow.rotation.x = -Math.PI / 2;
    world.add(mesh, sprite, shadow);
    return { mesh, mat, sprite, labelTex, shadow, peak: segPeak(i), center: segCenter(i) };
  });
  const verdictTex: Texture[] = [labelTexture('said /s/', '#E8B860', 320), labelTexture('clear', '#6FD9A3', 320)];
  const verdict = new Sprite(new SpriteMaterial({ map: verdictTex[0], transparent: true, opacity: 0, depthWrite: false }));
  verdict.scale.set(1.05, 0.32, 1);
  world.add(verdict);

  // ---- Breath particles ----
  const N = lite ? 650 : 1700;
  const pGeo = new BufferGeometry();
  const pPos = new Float32Array(N * 3);
  const seedA = new Float32Array(N * 3); // free cloud
  const seedU = new Float32Array(N); // position along the word
  const seedS = new Float32Array(N); // edge side / phase
  for (let i = 0; i < N; i++) {
    const u = Math.random();
    seedU[i] = u;
    seedS[i] = Math.random();
    const r = 0.6 + Math.random() * 2.6;
    const a = Math.random() * Math.PI * 2;
    seedA[i * 3] = (u - 0.5) * LEN * 1.25 + (Math.random() - 0.5) * 0.8;
    seedA[i * 3 + 1] = Math.sin(a) * r * 0.7;
    seedA[i * 3 + 2] = Math.cos(a) * r;
  }
  pGeo.setAttribute('position', new BufferAttribute(pPos, 3));
  const pMat = new ShaderMaterial({
    transparent: true,
    depthWrite: false,
    blending: AdditiveBlending,
    uniforms: { uColor: { value: new Color('#CFE6FF') }, uSize: { value: 26 * dpr }, uAlpha: { value: 0.8 } },
    vertexShader: /* glsl */ `
      uniform float uSize;
      varying float vFade;
      void main() {
        vec4 mv = modelViewMatrix * vec4(position, 1.0);
        gl_PointSize = uSize / -mv.z;
        vFade = smoothstep(14.0, 3.0, -mv.z);
        gl_Position = projectionMatrix * mv;
      }`,
    fragmentShader: /* glsl */ `
      uniform vec3 uColor;
      uniform float uAlpha;
      varying float vFade;
      void main() {
        float d = length(gl_PointCoord - 0.5);
        float a = smoothstep(0.5, 0.0, d);
        gl_FragColor = vec4(uColor, a * a * uAlpha * vFade);
      }`,
  });
  const points = new Points(pGeo, pMat);
  points.frustumCulled = false;
  world.add(points);

  // ---- Interaction and sizing ----
  const pointer = { x: 0, y: 0, tx: 0, ty: 0 };
  const onPointer = (e: PointerEvent) => {
    if (e.pointerType === 'touch') return;
    pointer.tx = (e.clientX / window.innerWidth) * 2 - 1;
    pointer.ty = (e.clientY / window.innerHeight) * 2 - 1;
  };
  window.addEventListener('pointermove', onPointer, { passive: true });

  let narrow = false;
  const resize = () => {
    const w = canvas.clientWidth || window.innerWidth;
    const h = canvas.clientHeight || window.innerHeight;
    narrow = w < 1024 || h > w;
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.fov = narrow ? 44 : 34;
    camera.updateProjectionMatrix();
  };
  resize();
  window.addEventListener('resize', resize);

  // Camera keyframes per story unit: [position, target]. Wide screens keep the object right of the text.
  const SHOTS: [Vector3, Vector3][] = [
    [new Vector3(-0.6, 0.5, 8.6), new Vector3(-2.4, 0.05, 0)],
    [new Vector3(-1.4, 1.0, 8.0), new Vector3(-1.8, 0, 0)],
    [new Vector3(-3.3, 2.6, 9.6), new Vector3(-2.9, 0.4, 0)],
    [new Vector3(-2.3, 1.9, 11.4), new Vector3(-2.9, 0.5, 0)],
    [new Vector3(3.2, 1.6, 10.8), new Vector3(2.4, 0.6, 0)],
    [new Vector3(-2.2, 1.0, 10.0), new Vector3(-2.1, 0.75, 0)],
    [new Vector3(-2.2, 1.0, 10.0), new Vector3(-2.1, 0.75, 0)],
  ];
  const camPos = SHOTS[0][0].clone();
  const camTarget = SHOTS[0][1].clone();
  const tmpP = new Vector3();
  const tmpT = new Vector3();
  let story = getStory();

  // ---- Frame ----
  let raf = 0;
  let running = false;
  let time = 0;
  let last = performance.now();
  let slowFrames = 0;
  let frames = 0;
  let readyCalled = false;
  let warm = 0;

  function update(dt: number) {
    const target = getStory();
    // Damped story position: smooth camera choreography on top of native scroll (none with reduced motion).
    story = reducedMotion ? target : lerp(story, target, 1 - Math.exp(-dt * 4));
    const s = story;
    const t = reducedMotion ? 0 : time;

    // Phases
    // Each scene is read with its panel mid-screen (story ≈ n.2 to n.6), so each change lands there.
    const ringSweep = clamp01((s - 0.8) / 0.9); // listening: 0.8 -> 1.7
    const ringOn = smooth(0.5, 0.9, s) * (1 - smooth(1.7, 2.0, s));
    const ringX = lerp(-LEN / 2 - 0.4, LEN / 2 + 0.4, smooth(0, 1, ringSweep));
    const split = smooth(1.7, 2.1, s); // gaps open between sounds
    // The ribbon is gone before the blocks are big: solids grow from the floor, they never cross-fade.
    const ribbonFade = 1 - smooth(1.9, 2.2, s);
    const rise = smooth(2.0, 2.45, s);
    const labels = smooth(2.2, 2.5, s) * (1 - smooth(4.4, 4.7, s));
    const said = smooth(2.25, 2.5, s); // scene 03: /θ/ is heard as /s/
    const fixed = smooth(3.35, 3.65, s); // late in scene 04, after the tip: clear
    const toMark = smooth(4.35, 5.0, s);

    // Ribbon (skipped once it has faded out)
    if (ribbonFade > 0.01) {
      const posArr = ribbonPos.array as Float32Array;
      const px = pointer.x * (LEN / 2);
      for (let i = 0; i <= COLS; i++) {
        const u = i / COLS;
        const seg = segmentOf(u);
        const c = segCenter(seg);
        let x = (u - 0.5) * LEN;
        x = lerp(x, c + (x - c) * 0.82, split);
        const behindRing = ringSweep > 0 ? smooth(ringX - 0.2, ringX - 0.9, x) : 0;
        const chaos = (1 - behindRing) * (1 - split) * (s < 1 ? 1 : 1 - ringSweep * 0.2);
        const e = envelope(u);
        const near = Math.exp(-((x - px) ** 2) / 0.6) * Math.abs(pointer.y) * 0.25;
        const h = e * 0.95 * (1 + 0.18 * chaos * Math.sin(u * 47 + t * 3.1)) + near;
        const twist = (0.9 * chaos + 0.25) * Math.sin(u * Math.PI * 2.4 + t * 0.55) + 0.15 * Math.sin(u * 11 + t * 1.7) * chaos;
        const cy = chaos * 0.32 * Math.sin(u * 9.0 + t * 0.9) + 0.06 * Math.sin(u * 3 + t * 0.4);
        const cz = chaos * 0.28 * Math.cos(u * 7.0 + t * 0.7);
        const ct = Math.cos(twist);
        const st = Math.sin(twist);
        // top row is index i, bottom row is i + COLS + 1
        posArr[i * 3] = x;
        posArr[i * 3 + 1] = cy + h * ct;
        posArr[i * 3 + 2] = cz + h * st;
        const j = i + COLS + 1;
        posArr[j * 3] = x;
        posArr[j * 3 + 1] = cy - h * ct;
        posArr[j * 3 + 2] = cz - h * st;
      }
      ribbonPos.needsUpdate = true;
      ribbonGeo.computeVertexNormals();
    }
    ribbonMat.opacity = ribbonFade;
    ribbon.visible = ribbonFade > 0.01;

    // Ring and scan line
    ringGroup.position.x = ringX;
    ringMat.opacity = 0.85 * ringOn;
    scanMat.opacity = 0.5 * ringOn * (ringSweep > 0 && ringSweep < 1 ? 1 : 0.3);
    ringGroup.visible = ringOn > 0.01;

    // Blocks
    const spacing = narrow ? 0.98 : 1.05;
    blocks.forEach((b, i) => {
      const hWord = 0.35 + b.peak * 1.6;
      const hMark = 0.5 + MARK[i] * 2.0;
      const h = lerp(hWord, hMark, toMark) * Math.max(0.001, rise);
      const x = lerp(b.center * 0.92, (i - 1.5) * spacing, toMark);
      const floor = -0.95;
      const w = lerp(1, 0.82, toMark) * (0.35 + 0.65 * rise);
      b.mesh.scale.set(w, h, w);
      // The mispronounced sound steps forward while it is being discussed.
      const lift = i === 0 ? 0.45 * smooth(0, 1, said) * (1 - toMark) : 0;
      b.mesh.position.set(x, floor + h / 2, lift);
      b.mesh.rotation.y = reducedMotion ? 0 : (1 - toMark) * 0.12 * Math.sin(t * 0.4 + i) + toMark * 0.05 * Math.sin(t * 0.3);
      b.mesh.visible = rise > 0.01;
      // Colour: the first sound is "said /s/" (ochre) then fixed (jade); in the mark, the third bar carries Signal.
      const col = b.mat.color.copy(CERAMIC);
      if (i === 0) col.lerp(OCHRE, said * (1 - fixed)).lerp(JADE, fixed * (1 - toMark) * 0.85);
      if (i === 2) col.lerp(SIGNAL, toMark * 0.9);
      // A little self-light so the verdict colour reads on the dark stage, not only where the key light hits.
      b.mat.emissive.copy(col).multiplyScalar(i === 0 ? 0.18 * Math.max(said * (1 - fixed), fixed * (1 - toMark)) : i === 2 ? 0.12 * toMark : 0);
      b.sprite.position.set(x, floor + h + 0.32, lift);
      (b.sprite.material as SpriteMaterial).opacity = labels;
      b.shadow.position.set(x, floor + 0.002, 0);
      (b.shadow.material as MeshBasicMaterial).opacity = rise * 0.9;
    });
    const b0 = blocks[0];
    verdict.position.set(b0.mesh.position.x, -1.3, 0.45 + b0.mesh.position.z);
    const vm = verdict.material as SpriteMaterial;
    vm.map = fixed > 0.5 ? verdictTex[1] : verdictTex[0];
    vm.opacity = labels * said * (fixed > 0.5 ? smooth(0.5, 1, fixed) : 1 - smooth(0, 0.5, fixed) * 2);

    // Particles: free cloud -> along the ribbon edges (listening) -> settling around the blocks
    const align = smooth(1.0, 2.0, s);
    const settle = smooth(2.3, 3.0, s);
    const markGlow = toMark;
    for (let i = 0; i < N; i++) {
      const u = seedU[i];
      const side = seedS[i] < 0.5 ? 1 : -1;
      const drift = reducedMotion ? 0 : Math.sin(t * 0.3 + i) * 0.15;
      const ax = seedA[i * 3] + drift;
      const ay = seedA[i * 3 + 1] + (reducedMotion ? 0 : Math.cos(t * 0.25 + i * 0.7) * 0.1);
      const az = seedA[i * 3 + 2];
      const ex = (u - 0.5) * LEN;
      const ey = side * envelope(u) * 1.05 + Math.sin(u * 40 + t) * 0.02;
      const ez = Math.sin(u * 13 + seedS[i] * 6) * 0.12;
      const seg = segmentOf(u);
      const bx = blocks[seg].mesh.position.x + (seedS[i] - 0.5) * 1.6;
      const by = 0.2 + (seedA[i * 3 + 1] * 0.8) + 0.6;
      const bz = (seedS[i] - 0.5) * 2.2 - 1.4;
      let x = lerp(ax, ex, align);
      let y = lerp(ay, ey, align);
      let z = lerp(az, ez, align);
      x = lerp(x, bx, settle);
      y = lerp(y, by, settle);
      z = lerp(z, bz, settle);
      pPos[i * 3] = x;
      pPos[i * 3 + 1] = y;
      pPos[i * 3 + 2] = z;
    }
    (pGeo.attributes.position as BufferAttribute).needsUpdate = true;
    pMat.uniforms.uAlpha.value = 0.75 - settle * 0.45 + markGlow * 0.1;

    // Camera
    const k = Math.min(SHOTS.length - 2, Math.max(0, Math.floor(s)));
    const f = smooth(0, 1, s - k);
    tmpP.lerpVectors(SHOTS[k][0], SHOTS[k + 1][0], f);
    tmpT.lerpVectors(SHOTS[k][1], SHOTS[k + 1][1], f);
    if (narrow) {
      // Phones: object centred and a little higher (the text sits below it), camera further back.
      tmpP.x *= 0.4;
      tmpT.x *= 0.15;
      tmpP.z += 2.4;
      tmpT.y -= 1.4;
    }
    pointer.x = lerp(pointer.x, pointer.tx, reducedMotion ? 1 : 1 - Math.exp(-dt * 3));
    pointer.y = lerp(pointer.y, pointer.ty, reducedMotion ? 1 : 1 - Math.exp(-dt * 3));
    tmpP.x += pointer.x * 0.35;
    tmpP.y -= pointer.y * 0.2;
    camPos.lerp(tmpP, reducedMotion ? 1 : 1 - Math.exp(-dt * 5));
    camTarget.lerp(tmpT, reducedMotion ? 1 : 1 - Math.exp(-dt * 5));
    camera.position.copy(camPos);
    camera.lookAt(camTarget);
    world.rotation.y = reducedMotion ? 0 : Math.sin(t * 0.1) * 0.04;
  }

  function frame(now: number) {
    const dt = Math.min(0.05, (now - last) / 1000);
    last = now;
    time += dt;
    update(dt);
    renderer.render(scene, camera);
    if (!readyCalled) {
      readyCalled = true;
      onReady?.();
    }
    // Adaptive quality: sustained slow frames lower the resolution, then the particle count.
    // Skip the first second (shader compiles); "slow" means under ~40 fps, so a 30 fps cap still counts
    // as slow only if it is sustained, and lite (phone) mode starts at a lower resolution anyway.
    frames++;
    if (warm < 60) {
      warm++;
      frames = 0;
    }
    else if (dt > 0.026) slowFrames++;
    if (warm >= 60 && frames >= 90) {
      if (slowFrames > 45 && dpr > 1) {
        dpr = 1;
        renderer.setPixelRatio(dpr);
        resize();
        pMat.uniforms.uSize.value = 26;
      } else if (slowFrames > 45) {
        pGeo.setDrawRange(0, Math.floor(N / 2));
      }
      frames = 0;
      slowFrames = 0;
    }
    if (running) raf = requestAnimationFrame(frame);
  }

  const start = () => {
    if (running) return;
    running = true;
    last = performance.now();
    raf = requestAnimationFrame(frame);
  };
  const stop = () => {
    running = false;
    cancelAnimationFrame(raf);
  };

  // Reduced motion: no continuous loop; one frame per scroll or resize.
  let pending = 0;
  const renderOnce = () => {
    cancelAnimationFrame(pending);
    pending = requestAnimationFrame((now) => {
      last = now;
      frame(now);
    });
  };
  const onScroll = () => renderOnce();
  const onVisibility = () => {
    if (reducedMotion) return;
    if (document.hidden) stop();
    else start();
  };
  if (reducedMotion) {
    window.addEventListener('scroll', onScroll, { passive: true });
    window.addEventListener('resize', onScroll);
    renderOnce();
  } else {
    document.addEventListener('visibilitychange', onVisibility);
    if (!document.hidden) start();
  }

  // Lost context: stop drawing and hand back to the poster; the page recreates the scene on its next visit.
  const onContextLost = () => {
    stop();
    onLost?.();
  };
  canvas.addEventListener('webglcontextlost', onContextLost);

  return {
    dispose() {
      stop();
      cancelAnimationFrame(pending);
      window.removeEventListener('pointermove', onPointer);
      window.removeEventListener('resize', resize);
      window.removeEventListener('scroll', onScroll);
      window.removeEventListener('resize', onScroll);
      document.removeEventListener('visibilitychange', onVisibility);
      scene.traverse((o) => {
        const m = o as Mesh;
        m.geometry?.dispose?.();
        const mat = m.material as { dispose?: () => void; map?: Texture | null } | undefined;
        mat?.map?.dispose?.();
        mat?.dispose?.();
      });
      blocks.forEach((b) => b.labelTex.dispose());
      verdictTex.forEach((t) => t.dispose());
      shadowTex.dispose();
      canvas.removeEventListener('webglcontextlost', onContextLost);
      room.dispose();
      env.dispose();
      pmrem.dispose();
      renderer.dispose();
      // Free the context now, not at garbage collection (browsers cap live contexts at about 16).
      renderer.forceContextLoss();
    },
  };
}
