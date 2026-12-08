export default `
:host {display:block; min-width:0; color:inherit; font-variant-numeric:tabular-nums}
* {box-sizing:border-box}
[hidden] {display:none!important}
form {display:flex;align-items:end;flex-wrap:wrap;gap:.55rem 1rem;margin:0 0 .8rem}
label {display:grid;gap:.2rem;font-size:.86em;min-width:0}
.search {flex:1 1 15rem}
#facets {font-size:.9em}
#facets[open] {order:3;flex-basis:100%}
#facets summary {padding:.55rem 0}
#filters {display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,9rem),1fr));gap:.5rem}
button,input,select {font:inherit;color:inherit;background:Canvas;border:1px solid color-mix(in srgb,currentColor 40%,transparent);border-radius:.3rem;padding:.45rem;min-width:0;max-width:100%}
button,summary {cursor:pointer}
:focus-visible {outline:2px solid Highlight;outline-offset:2px}
#count:not(:empty) {margin:.6rem 0;font-size:.9em}
#list {border:1px solid color-mix(in srgb,currentColor 24%,transparent);border-radius:.45rem;overflow-wrap:anywhere}
#list:empty {display:none}
.branch, .leaf {min-width:0}
.branch > summary,.leaf > summary {display:grid;grid-template-columns:.7rem minmax(0,1fr);align-items:baseline;gap:.18rem .5rem;padding:.52rem .7rem;list-style:none;line-height:1.35}
.branch > summary::-webkit-details-marker,.leaf > summary::-webkit-details-marker {display:none}
.branch > summary::before,.leaf > summary::before {content:"";align-self:start;margin-top:.35rem;width:.38rem;height:.38rem;border:solid currentColor;border-width:0 1.5px 1.5px 0;transform:rotate(-45deg)}
details[open] > summary::before {transform:rotate(45deg)}
.line,.stats {display:flex;align-items:baseline;gap:.35rem .65rem;flex-wrap:wrap;grid-column:2}
.line {justify-content:space-between}
.ratio {font-size:.85em;white-space:nowrap}
.stats,.leaf .state {font-size:.77em}
.state {white-space:nowrap;font-weight:550}
.state::before {content:"";display:inline-block;width:.53em;height:.53em;border-radius:50%;background:currentColor;margin-right:.28em;vertical-align:.08em}
.state.zero::before {background:transparent;border:1px solid currentColor}
.s0,.all {color:light-dark(#16633e,#86dfa8)}
.s1 {color:light-dark(#934600,#ffbd79)}
.s2 {color:light-dark(#a12b36,#ff9fa9)}
.s3 {color:light-dark(#505b68,#b8c3ce)}
.reading {font-size:1em}
.children {margin-left:.82rem;border-left:1px solid color-mix(in srgb,currentColor 24%,transparent)}
.depth-0 > .children {margin:0;border:0}
.children > details {border-top:1px solid color-mix(in srgb,currentColor 15%,transparent)}
.depth-0 > summary {background:color-mix(in srgb,currentColor 6%,transparent)}
summary:hover {background:color-mix(in srgb,currentColor 4%,transparent)}
.detail {padding:0 .8rem 1rem 1.9rem;overflow-wrap:anywhere}
dt {font-weight:600;margin:.45rem 0 .1rem;font-size:.9em} dd {margin:0}
a {color:inherit;text-decoration:underline}
@media (max-width:600px) {
  form {gap:.25rem .7rem}
  .children {margin-left:.35rem}
  .branch > summary,.leaf > summary {padding:.6rem .45rem;column-gap:.28rem}
  .stats {column-gap:.5rem}
  .detail {padding-left:.8rem}
}
`;
