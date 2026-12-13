# Glossary

| Term | Meaning | Rust |
| --- | --- | --- |
| GLP | GGUF Layer Projection: a GGUF v3 control-vector file with direction.N tensors and glp.* metadata (docs/spec/GLP.md) | `glp` module |
| lane | a serving recipe: model + engine + hosts (lanes/<name>/) | `Lane` |
| direction.N | unit direction applied at layer N (N is the layer index, not +1) | `Direction` |
| alpha | projection strength, h <- h - alpha (h.d) d | `alpha` |
| omp | the agent client whose session journals `task` reads | `task` |
