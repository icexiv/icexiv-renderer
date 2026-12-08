export default `
:host {display:block;min-width:0;color:inherit;font-variant-numeric:tabular-nums}
* {box-sizing:border-box}
[hidden] {display:none!important}
#totals {font-weight:650;margin:.8rem 0}
form {border-block:1px solid color-mix(in srgb,currentColor 25%,transparent);padding:.9rem 0}
label {display:grid;gap:.25rem;min-width:0;font-size:.87em}
#filters {display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,8.4rem),1fr));gap:.6rem;margin:.6rem 0}
button,input,select {font:inherit;color:inherit;background:Canvas;border:1px solid color-mix(in srgb,currentColor 35%,transparent);border-radius:.3rem;padding:.45rem;max-width:100%;min-width:0}
button,summary {cursor:pointer} button:disabled {opacity:.5}
#count,small,dt {font-size:.86em}
summary {padding:.72rem .1rem;overflow-wrap:anywhere}
small {display:block;margin:.2rem 0 0 1rem;opacity:.8}
#list>details {border-bottom:1px solid color-mix(in srgb,currentColor 18%,transparent)}
.detail {padding:0 .8rem 1rem;overflow-wrap:anywhere}
dt {font-weight:600;margin:.45rem 0 .1rem} dd {margin:0} a {color:inherit;text-decoration:underline}
nav {display:flex;justify-content:space-between;align-items:center;margin:.8rem 0}
`;
