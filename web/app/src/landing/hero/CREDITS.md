# Landing hero assets

| File | Title | Author | Source | Licence |
| --- | --- | --- | --- | --- |
| `desk-wall-1200.webp`, `desk-wall-2000.webp` | White wall, wooden desk and desk lamp (Unsplash photo `3A4XZUopCJA`) | see source page | https://unsplash.com/photos/3A4XZUopCJA | Unsplash License |
| `notebook.webp` | Open spiral notebook with handwriting and a pen (cut out of Unsplash photo `6e7F96dBlAA`) | see source page | https://unsplash.com/photos/6e7F96dBlAA | Unsplash License |
| `leaf-shadow.jpg` | Foliage shadow on a white wall (crop of Unsplash photo `x81b75MnWWI`) | see source page | https://unsplash.com/photos/x81b75MnWWI | Unsplash License |
| `stand-front.webp`, `stand-top.webp` | Phone on a wooden stand (front and top faces of the stand, unwarped) | see source page | https://unsplash.com/photos/IvFxrW3x274 | Unsplash License |

How they were made (all edits are photographic: pixels from these photos only, nothing drawn):

- `desk-wall-*`: from the 2400 px original. The clothes rail behind the lamp was retouched out by
  filling it with the photo's own wall (a grid of wall medians, lamp kept). Grade: saturation -10%,
  white balance pulled 7% toward the UI neutral #F6F7FB, shadows nudged cool, highlights on the wood
  warmed slightly. Exported at 1200 and 2000 px (about 41 KB and 83 KB). The page mirrors it so the
  window light comes from the left.
- `notebook.webp`: the notebook and pen cut out along their outline, laid flatter (height x0.55) to
  match the room's low camera, kept at the photo's own exposure (no lift), slightly warmed and
  desaturated to sit with the wall, WebP with alpha.
- `leaf-shadow.jpg`: the right third of the photo, mirrored, grey, mapped so the deepest shadow
  darkens the wall by about 14%; used as a multiply layer on the left 30% of the wall.
- `stand-*.webp`: the wooden stand's front and top faces mapped flat with a 4-point perspective
  (homography) from the 2400 px original, then shifted from tungsten to daylight oak (OKLCH hue
  about 61-63). The page uses the hole-free left quarter of the front face.

The phone (`../PhoneResult.tsx`), the stand's light gradient and edge highlight, and every cast shadow
(`../LandingHero.module.css`) are built in code for Clearspeak.
