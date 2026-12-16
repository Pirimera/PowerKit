# ScreenRuler

[User guide](README.md) · [Türkçe](tr/screen-ruler.md)

ScreenRuler measures the size of a rectangle you draw or the distance
between edges it detects on the screen.

## Measure

Press Win+Ctrl+Shift+M, choose **ScreenRuler** in the tray menu or select
**Start measuring** on the Screen Ruler page. The toolbar first opens at
the top of the main display. Choose a tool there or use its shortcut.

| Tool | Shortcut | Measures |
| --- | --- | --- |
| Bounds | Ctrl+1 | The rectangle you drag |
| Spacing | Ctrl+2 | The distance to the nearest edges around the pointer, in both directions |
| Horizontal spacing | Ctrl+3 | The same, left and right only |
| Vertical spacing | Ctrl+4 | The same, up and down only |

- **Bounds** copies the rectangle's dimensions when you release the mouse
  button. You can draw another rectangle immediately.
- With a **spacing tool**, click without Shift to copy the measurement
  and close the toolbar.
- Hold **Shift** as you release the mouse button to keep a measurement on
  screen. Subsequent copies include the kept measurements, one per line.
- Select the active tool again to clear the marks and use the desktop while
  the toolbar stays open. Switching tools also clears the marks.
- Press **Esc** to finish. In Bounds, Esc also copies any kept rectangles
  and a rectangle you are dragging with the mouse. The close button simply exits.
- To move the rounded toolbar, hold the primary mouse button on the dotted
  grip and drag. The grip tooltip disappears while you drag. The toolbar
  stops when you release the button. A single click leaves it in place.
  It reopens at that position until PowerKit exits.
- Switching apps cancels a drag. Locking or disconnecting the Windows session
  or putting the computer to sleep closes ScreenRuler.

## Measure by keyboard

Choose a tool and move the pointer onto the area to measure. Each **arrow**
key moves it one screen pixel. Hold **Ctrl** for ten pixels per step.

- In **Bounds**, press **Enter** at the first corner, move to the opposite
  corner and press **Enter** again to copy. **Esc** cancels an unfinished
  keyboard rectangle. Press it again to finish the session.
- In a **spacing tool**, press **Enter** to copy and close.
- Finish with **Shift+Enter** to keep the measurement on screen.
- Use **Tab** or **Shift+Tab** to focus toolbar or list buttons and **Space**
  to activate one. An arrow key returns to measuring.

## Review measurements

Right-click the toolbar or press **Ctrl+L** to show or hide **Measurements**.
The list opens above the toolbar if there is too little room below it.
Results appear in the order you took them, including earlier tools.
Point at a row to highlight its location, even when no tool is selected.
Use the row buttons to copy or remove it. Removing a kept
measurement also removes its on-screen mark. **Copy all** puts one result per
line on the clipboard. **Clear all** removes all results and kept marks.

Changing tools clears the on-screen marks but keeps the list. Closing
ScreenRuler or changing the display layout clears the list. Nothing is saved
to disk. Use Shift when taking several spacing measurements in one session.

## Adjust edge detection

Spacing tools check nearby rows or columns for a consistent change in
color. This helps them find faint panel edges and thin dividers. Raise the
tolerance above 30 to ignore more of these subtle changes. Regions with
identical pixels need a visible boundary to measure them separately.

Each wheel notch changes the tolerance by 15. Small movements on a precision
wheel add up to a full notch. Raise the tolerance if lines stop too early on
a gradient. Lower it if they run past a faint edge. This adjustment lasts
until you close the toolbar or change **Pixel tolerance** in settings.
The toolbar briefly shows the value on a scale from 0 to 255. Press **Ctrl+0**
to restore the saved tolerance.

## Settings

| Setting | What it does |
| --- | --- |
| Measurement shortcut | Default Win+Ctrl+Shift+M |
| Default mode | The tool that is selected when the toolbar opens. Default None |
| Capture the screen continuously while measuring | By default, you measure a snapshot taken when you select a tool. Turn this on to draw Bounds over live content or have spacing tools follow changes on the display under the pointer |
| Per-channel edge detection | By default, tolerance applies to the sum of the red, green and blue differences. Turn this on to apply it to each channel separately |
| Pixel tolerance | How different two pixels must be to count as an edge. Default 30 |
| Unit | Shows inches, centimetres, millimetres or DIP beside the pixel value. Default pixels only |
| Draw feet on cross lines | Draws small end marks on the measuring lines. On by default |
| Line style | **Fixed color** uses the selected color by default. **Auto contrast** switches between black and white along a line as the background changes. **Outlined** adds a contrasting border to the selected color |
| Line color | Default `#FF4500`. Hidden when Auto contrast is selected |
| Show a confirmation when a measurement is copied | Briefly shows the result after a successful copy, even if the tool closes. On by default |

## Clipboard and units

ScreenRuler shows pixels alongside any extra unit. It copies only the
selected unit and omits the `px` suffix for pixels. Each measurement uses
its own display's scaling for DIP and reported size for physical units.
When Windows provides no physical size, inches, centimetres and millimetres
are estimates based on 96 pixels per inch.

If the clipboard stays busy, choose **Retry** to copy the same measurement
or **Cancel** to keep measuring.

Automated tests use synthetic data and isolated PowerKit windows. Dragging
with a physical mouse and moving between monitors have not been tested by hand.
