# 03 · Reference sites: richardlan.com and igloo.inc

Inspected 2026-12-10 in a real browser (the Claude desktop app's browser pane on Richard's machine). The cloud container's network policy blocks both hosts, so automated Playwright capture there was not possible; the capture script is kept in the research notes for when the hosts are allowed.

## richardlan.com (primary reference)

Screens: `screens/reference/richardlan-0*.jpg`.

**Technology (measured):** three.js r187 (`window.__THREE__`), Next.js (Turbopack chunks), a single fixed full-viewport canvas behind the DOM, **native document scrolling** (body overflow visible, no Lenis/GSAP globals), about 28,400 px of scroll height at a 768 px viewport (≈37 screens). Text is real DOM text over the canvas.

**Type:** Ronzino (a grotesk with a Helvetica Neue fallback), 600 weight for the 74 px name, 400/16–17 px body; a monospace (ui-monospace / SF Mono / JetBrains Mono) at 10–13 px for captions, figure labels and the scroll hint. Large section titles ("Background", "Interests", "Projects") appear in a dimmed grey at the lower left as the camera arrives.

**Composition and scenes:**
- Hero: a single art-directed object, "Fig. 01 Manifold, circles of the Hopf fibration, each linked with every other", rendered as glossy red-orange ribbon tori, placed right of centre with the headline left-aligned over generous negative space. The figure caption is a scientific-plate style label in mono, which gives the object a reason to exist.
- Space is deep black with a sparse star field and **coloured particle nebulae** (teal, orange, magenta, blue) that act as scene markers.
- Scroll travels the camera through space: transitional geometry (a teal wire lattice polyhedron) passes the camera, then an **orbital system** of named artifacts ("Interests"), then nebula clouds ("Projects"), then **constellation-line networks** linking nodes, with small physical artifacts (a paper plane) as anchors.
- Right edge: a numbered section index ("01 Richard", "03 Projects", "05 Interests") with a short rule marking the active section; bottom-left mono hint "Scroll to travel. Select an artifact to open it."
- Restraint in chrome: name at top-left, three text links top-right, a small "email me" at bottom-right.

**What makes it work:** one recognisable object per scene with a caption that explains it; real mathematical geometry rather than decoration; camera travel tied to native scroll; quiet, small type for chrome against one large headline; colour comes from the particles, not the UI.

## igloo.inc

Screen: `screens/reference/igloo-loader.jpg`.

**Technology (measured):** three.js r165, about 17 Draco-compressed meshes (`igloo.drc`, `igloo_cage.drc`, `shattered_ring2.drc`, `smoke_trail.drc`, `mountain.drc`, `intro_particles.drc`, …) and KTX2 textures, including **text rendered in WebGL from data textures** (`IBMPlexMono-Medium-datatexture.ktx2`, `blurrytext.drc`). `html` and `body` are `overflow: hidden`: scrolling is fully virtual. `document.body.innerText` is empty: there is no DOM text for screen readers or search. A mono ASCII-dash loader on a flat cool grey is shown while about a dozen MB of assets stream.

In the browser pane the scene stayed on the loader (the pane was running as a background page, which throttles WebGL); the analysis of its composition below is from the asset list and general familiarity with the site, and is marked as such.

**Composition (from assets, lower confidence):** a single glacial igloo object, a wire "cage" and outline version of it, a shattered ring with smoke, a floor and mountain; frosted, translucent ice materials under cold, high-key light; IBM Plex Mono throughout; sound design (`sound-datatexture`).

**Lessons:** objects are treated as **physical artifacts with material identity** (ice, frost, smoke), each with a wireframe/"cage" alter ego that suggests structure under the surface. That is directly relevant to "from sound to structure".

**What not to copy:** virtual scroll, all text in WebGL (no accessibility, no selection, no find-in-page), a long blocking loader, heavy asset weight.

## Lessons for ClearSpeak (original direction, not a clone)

Do:
1. One sculptural object per scene, with a short caption that says what it represents ("Fig. 02 · Your take, 1.8 s, as a surface").
2. Native scroll drives a camera along a path; the DOM text stays real, readable, selectable and keyboard reachable.
3. Studio lighting on a mid-dark ground (deep graphite, not pure black), so objects read as physical: key, rim and soft fill, environment reflections.
4. Give objects a "structure" twin (wire lattice) and a "surface" self, and use the transformation between them as the story.
5. Small mono captions + one large grotesk headline; chrome in the corners; a numbered section index on the right edge.
6. Colour from light, not UI: one cool spectral accent family in the scene; the UI stays neutral.
7. Poster-first: the hero headline and CTA are HTML and visible before any 3D loads; the scene fades in.
8. Section index doubles as navigation (buttons that scroll to sections).

Don't:
1. Virtual scroll or `overflow: hidden` on the body.
2. Text inside WebGL.
3. Blocking loaders; the page must work with no WebGL at all.
4. Generic space/galaxy imagery as ClearSpeak's identity (that is Richard's site's signature); ClearSpeak's world is acoustic: air, waves, vocal tract, phonemes.
