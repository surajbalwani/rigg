# Design style

How rigg's screens are laid out and how its drawings look, so a new one fits next to the others. Colors, fonts and corner radii for the whole app are the tokens in [app/src/index.css](app/src/index.css), and the screen mockups are in [design/mockups](design/mockups).

## Screens and buttons

Before adding a button, say what kind it is. The kind decides where it goes.

| Kind                              | Where                                                                                       |
| --------------------------------- | ------------------------------------------------------------------------------------------- |
| Going back                        | An arrow at the far left of the title. Never in a button row                                |
| The decision this screen asks for | The button row: at most two, the way out on the left and the main action on the right       |
| Looking closer, such as details   | A quiet text button below the row                                                           |

- One green button per screen or dialog, for the thing most people should do next.
- An icon button has an `aria-label` and a tooltip, and is at least 40px in each direction.
- A button says one or two words. When the choices share words, put those above as a question and leave only the difference on the buttons. Say what each does in a line or two under it, not in a paragraph above.
- Repairs, errors and anything that removes something use plain words.
- Look at a screen the way someone new to it would, at full size and in a narrow window. Can you tell in three seconds what to press? Does anything sit next to something it has nothing to do with?

## Drawings are ink doodles

A drawing should look like someone sketched it for you on a dark page: white pen lines, simple faces, and one touch of green.

When a drawing explains what the app does, show the problem first and the fix after it.

Draw when a picture says something the words don't, such as on an empty page. Don't decorate working screens like lists, settings or errors.

## Lines and color

| Part                              | Rule                                                                               |
| --------------------------------- | ---------------------------------------------------------------------------------- |
| Lines                             | `stroke-fg`, 4 wide, round caps and joins                                          |
| Eyes, and things held in the hand | 6 to 7 wide                                                                        |
| Inside of shapes                  | `fill-surface`, so a shape in front hides what is behind it                        |
| Background objects                | The same lines at 35% opacity                                                      |
| Green                             | `stroke-accent`, for the one thing the drawing is about, plus one small echo of it |
| Glow                              | At most one, soft, behind the green part                                           |

Use the tokens, never hex values. No other colors, shading, gradients or shadows.

## Characters

A doodle is low effort on purpose, but you must know who it is at a glance. Before drawing, name the two or three marks nobody else has, then draw those big and everything else plain.

- Keep it pleasant and a little funny. Everyone looks happy to be there: smiles, raised eyebrows, one silly detail. Show age with a few thin laugh lines; sunken cheeks and drooping lines turn a doodle gloomy.
- Test it: cover the labels and shrink the drawing to the size of a thumbnail. If you can't name the character, make the marks bigger.
- If the marks say who it is, leave the label off.
- Heads are ovals, bodies are narrow, and arms end in small rounded hands.
- Eyes are two short lines, and the mouth is a smile: one curve, or a grin filled with `fill-fg`.
- Show age and status with height.
- Never use skin color or a mocking caricature as a mark.
- Draw every line yourself. Don't trace film stills, photos of actors, logos or other people's art.

## The hand-drawn wobble

Draw clean paths and let the `ink-wobble` filter shake them. Put it on the group that holds the lines, and keep labels, arrows and sparks outside that group so they stay readable.

```tsx
<filter
  id="ink-wobble"
  x="-5%"
  y="-5%"
  width="110%"
  height="110%"
  colorInterpolationFilters="sRGB"
>
  <feTurbulence baseFrequency="0.012" numOctaves="1" seed="4" />
  <feDisplacementMap in="SourceGraphic" scale="9" />
</filter>
```

## Labels and arrows

- One to three words each. Use as few as the picture needs.
- Each label has one curved arrow, 4 wide, whose tip stops just short of what it names.
- A drawing about toolchains shows several of them, never Node.js alone.
- The app's name comes from `APP_NAME` in [brand.ts](app/src/brand.ts), never typed in.

## Icons

New icons are ink doodles too, and live in [Icons.tsx](app/src/components/Icons.tsx).

- Use the `Doodle` helper there: drawn at 24px, a 24 by 24 `viewBox`, `currentColor`, round caps and joins, and no fill.
- Draw the wobble into the path, enough to see at real size: bowed, uneven lines, and corners that overshoot or don't quite meet. Don't use the `ink-wobble` filter, which blurs lines this small.
- One object, one mark that identifies it, and no more than about four strokes.
- The icon takes its color from the button or link around it. Don't make it green yourself.
- Check it at 24px, next to the other icons.
- Brand logos of tools, such as Node.js or Python, stay the official Simple Icons versions. The window buttons stay plain.

## Selection

Everything that can be selected looks the same: menu items, lists, filters and presets.

- Selected: a flat `bg-selected` background and `text-fg`. Not selected: `text-muted`, no background.
- Nothing else. No green, bar on the left, glow, border or drawing. Green is for actions and good news.
- A screen stays the same size for one toolchain or a hundred. Ask one question about all of them and let one click do the work; never add a step, button or section per toolchain. Check every such screen with 1, 12 and 100.
- A drawing names five things at most, then "+N".
- Two "looking closer" buttons on one screen share one row, never two stacked lines. Only one is open at a time, right below the row.
- After the work, show only what is left for the user: one line each with the reason, and one button that tries all of it again.
- Set `aria-current` or `aria-pressed` too, so the look is never the only signal.

## Before the app is on PATH

Until then, the app shows everything and changes nothing.

- Every button that installs, switches, updates or removes something is an [ActionButton](app/src/components/ActionButton.tsx), new features included. Before then it stays visible but disabled; hovering says why, and clicking leads to Settings.
- Buttons that only look, filter, rescan or dismiss are ordinary buttons and always work.

## Alerts on Home

- Home shows at most one amber alert, between the heading and the tabs: one line on what is wrong, one on what it means, one button that fixes it, and a × to dismiss it. Its button is a plain one, so green stays with the screen below.
- No alerts on other pages or in the sidebar. What an alert offers is always in Settings too, so dismissing it loses nothing.

## Building a drawing

- Write it as a React component with inline SVG and a `viewBox` 640 wide. Don't add PNG, JPEG or GIF files.
- Keep it under 10 KB of source. If it needs more, it has too much detail.
- Give the `<svg>` `role="img"` and an `aria-label` that says what happens in the picture, labels included.
- Don't animate it.
- Don't write tests for how a drawing looks. Test only what behaves, such as a label that follows `APP_NAME`.
- Judge it by eye: look at it in the app at full size and in a narrow window before you call it done.
