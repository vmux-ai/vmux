# SDK Core Compatibility Tests

Independent Cargo workspace verifying the public Vmux SDK without the Vmux renderer, product profile, or workspace `[patch.crates-io]` overrides.

```sh
vmux dx test sdk
vmux dx test sdk --git
```

See [Framework overview](../../../docs/dx/framework.md) and [Testing and plugin authoring](../../../docs/dx/framework/framework-testing-and-plugins.md) for composition rules, version pinning, and adapter contracts.
