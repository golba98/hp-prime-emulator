# Calculator apps

The Native calculator includes the HP Prime's main apps. This page shows what
each one can do today and what is still missing. With the
[G1 Firmware engine](calculator.md#engines), all apps are HP's own and behave
as on a real calculator.

## Application Library

**Apps** opens a four-column library of the 17 supported apps.

- Use the arrows, or type the first letters of a name, to highlight an app;
  then press Enter or **Start**. Tapping an icon opens it directly.
- **Sort** offers chronological, alphabetical and fixed order.
- The grid, selection, fonts and softkeys follow the calculator's layout. The
  icons are drawn by this project and do not reproduce HP's artwork.

## Function

### Symbolic view

The Symbolic view has ten definitions, **F1–F9 and F0**, edited inline.

- **Edit** changes a definition. The check button includes or excludes it from
  plots and tables.
- **Show** displays the whole expression. **Eval** replaces references to other
  definitions with their expressions.
- Tap a colour square and **Choose** a basic plot colour.
- Definitions may reference unchecked rows. The editor keeps the Home draft
  while you work.
- Colours, selection and definitions are saved.

### Using definitions from Home and PPL

Home and PPL programs can call the definitions, including through `EXPR` and
CAS operands.

| You write | What happens |
|---|---|
| `F1:="X^2+1"` | Assigns the definition (a quoted expression) |
| `Function.F1:=42` | Assigns from another app |
| `F1` or `F1()` | Returns the definition, without substituting Home `X` |
| `F1(2)` | Evaluates the definition at 2 |
| `Function.F1(2)` | Evaluates with the caller's app settings and the Function app's namespace |
| `F1:=""` | Clears the definition and its checkbox |

- Calls accept numeric lists, complex numbers and integers converted to
  numbers.
- Numeric and integer literals keep their types. Expressions such as `X+0` and
  `2+3` stay symbolic.
- A literal complex pair such as `(1,2)` is stored as written and reads back as
  `1+2*i`.
- PPL assignment keeps checked rows checked and leaves new rows unchecked.
  Invalid assignments keep the old definition. Edits in the app replace an
  assigned value. Definitions survive a restart.

### Symbolic Setup

**Shift+Symb** opens Function Symbolic Setup: an angle measure, number format
and complex mode for this app, independent of Home settings.

- Number formats include Floating and Rounded, with 0–11 digits (on the tested
  firmware revision).
- **Choose**, the dropdown arrows and keyboard navigation all work.
- Delete restores the selected setting; Shift+Esc returns every app override
  to System.

### Numeric view

**Num** opens a table of the checked definitions.

- Edit an X value directly, use **Go To**, or change the step with **Zoom**.
- **More** has font sizes and selection controls.
- **Shift+Num** opens Numeric Setup: Automatic or Custom values, with start,
  positive step and zoom factor. Custom rows can be inserted, deleted, sorted
  or swapped through a two-field dialog.
- These values belong to the app and persist independently of Home and other
  apps.

Table values keep calculator decimals beyond binary floating-point range.
Undefined and non-real cells show **NaN**, while valid complex Function calls
keep their type in Home and PPL. Overflow saturates at the largest finite
calculator value.

## Statistics 1Var and 2Var

- Editable D/C column tables, shared with PPL programs.
- Five analysis definitions with selectable integer frequency columns,
  summaries and plots.
- **Edit** uses the calculator's expression editor; **Make** fills a column
  from a list expression.
- Statistics 2Var offers 13 fits, including User Defined (an expression in X)
  and Logistic (using the current L variable).
- **Plot** provides zoom, sampled trace, Go To, fit visibility and the fit's
  equation.

Screens and results are tested against documented controls.

## Geometry

A full-screen drawing canvas.

1. Choose a tool from **Cmds**.
2. Tap a location or object and press Enter to confirm each selection.
3. Press Esc to finish the tool.

Free points can be dragged. **Symb** edits named definitions and **Num**
evaluates measurements; check a measurement to show it on the drawing.
Constructions and measurements update when their points or calculator values
change. The tools cover points, lines, segments, rays, circles, triangles,
selected point transformations and measurements.

## Spreadsheet

A cell grid with inline maths editing.

- **Move** with the arrow keys; **Go To** accepts an address, range or saved
  name.
- **Select** with **Select**, by dragging, or by tapping row and column
  headers.
- **Enter** moves down; **Go →** switches to moving right.
- **Format** sets names, number formats, font size, text and fill colours,
  alignment, quote display, and row and column sizes (`-1` restores automatic
  sizing). Forms keep invalid drafts so you can correct them.
- An entry without `=` keeps its value; a formula beginning with `=`
  recalculates from current Home values. `SUM` and `AVERAGE` accept blocks,
  including named blocks.
- Formatting and contents persist.

From Home and PPL:

- Read or assign `Spreadsheet.A1`, absolute references and single-cell names.
  `EXPR` uses the same typed values.
- Attribute `(1)` reads or copies a formula's definition; `(3)` accesses the
  number format.
- CAS arithmetic can read worksheet operands.
- Cancelling a PPL `INPUT` or `CHOOSE` keeps a retained formula; confirming
  stores the new value.

Qualified reads recalculate from live Home values. The firmware can keep a
cached result within a running program, so refresh timing can differ.

## Not yet available

| App | Missing |
|---|---|
| Application Library | Graph 3D, DataStreamer, saving custom apps, app Reset |
| Function | Custom colours, complete plot analysis tools, typed copying from the table, worksheet formulas that call Function definitions. Other graph views use simpler layouts |
| Statistics | More than 1,000 rows per column, 1Var charts other than Histogram, marker and colour choices, the Prime's range form of Make. Complete firmware parity |
| Geometry | Exact CAS geometry, point-on-curve, function, tangent and trace tools, geometry objects in Home and PPL |
| Spreadsheet | CAS cell evaluation and qualified assignment, other attribute slots, row and column formulas, sorting, worksheet `CHOOSE` controls, block paste |
