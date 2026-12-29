# Workspace theme

Quasar supplies the components, the page layout and the spacing classes.
`../quasar.variables.scss` sets its colours and button font; change the theme
there first. `theme.scss` is the entry point for what Quasar does not cover:
`tokens` defines the 4 px spacing scale and control dimensions, `base` and
`workspace` own the page frame, and `controls` adjusts Quasar buttons and fields
for touch and keyboard. Every control is a Quasar component; only the cards of
the topology drawing are native buttons, styled in `topology`. Components retain
domain-specific geometry.

Buttons have one 44 px minimum height, pill radius and typography. Use
`unelevated color="primary"` for the committing or main action, `outline` for
secondary actions, `flat` for inline ones and `color="negative"` for destructive
intent. `aria-pressed` and the active navigation state identify selection.
Resource names and sort headings are inline actions; round icon buttons need an
accessible label. Labels may wrap rather than truncate an action's meaning.

The theme supplies hover, pressed, focus-visible and disabled states. Disabled
controls stay legible. Do not encode unknown inventory knowledge by fading
interactive controls. Shared appearance belongs here rather than in a page's
scoped CSS. Responsive changes may rearrange actions without changing their
meaning, and retain the accessible label and keyboard path.

`scene` owns the physical canvas, inspector and responsive selection layout.
Phone lists reserve no checkbox column until Select is enabled. Tablet lists
show selection controls; fine-pointer desktop lists reveal them on hover,
keyboard focus or an active selection. Hidden controls must not prevent keyboard
access on desktop or leave an empty column on a phone.
