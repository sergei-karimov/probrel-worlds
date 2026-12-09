# M0 CyberFork — technical M0 pack

**Validation status: `synthetic`.** Nothing in this pack is calibrated. The
results describe the behaviour of the model, not real-world cyber losses.

This is the technical pack of the M0 walking skeleton, not the CyberFork pack
planned for M4.

## Origin

`model.probrel` wraps the `annual_loss` model of Probrel's
`examples/cyber_loss.probrel` at commit
`909710c841fd6ab39d74e1ee925ab89c706cd8c0` for Worlds ABI `0.1-m0`:

```text
model simulate(world: World, context: ExecutionContext) -> SimulationResult
```

Unchanged from `cyber_loss`:

- records `Company` and `Coefficients` and the base values of the example;
- `frequency`, `country_multiplier`, `industry_multiplier`, `severity_rate`;
- the shared "bad year" factor `Gamma(4.0, 4.0)`;
- Poisson incident counts for the confidentiality, integrity and availability
  channels with rates `c`, `0.7 c`, `1.3 c`, where `c = exp(frequency)`;
- Gamma severities with shapes 2.0 / 2.5 / 1.8 and the same base rates.

## Assumptions added for the ABI

1. **Events.** Every incident is an event `(tick, kind, "company", loss)` with
   kind `incident.confidentiality`, `incident.integrity` or
   `incident.availability`.
2. **Incident month.** The original model has no timing. Each incident gets a
   month `tick` drawn uniformly from `0 .. horizon_ticks - 1` (12 months). The
   month does not affect any loss.
3. **Metrics.** `annual_loss` is the sum of the incident losses (the same
   quantity as `annual_loss` in `cyber_loss`); `incident_count` is the number of
   incidents. The loss unit of the example is not stated, so the pack calls it
   "model loss units".
4. **Random stream.** Severities are drawn per incident in channel order, so
   the loss distribution matches `cyber_loss`, but individual draws differ from
   the example because the month draws are interleaved.

## Editable parameter

`/company/protection_score` (number, 0..1). It enters the log incident rate
with coefficient `protection = -0.4`; a higher score lowers the expected number
of incidents. No claim is made that a real protection investment has this
effect.

## Not in M0

No exogenous noise streams (the NoiseBundle is empty), no shared noise between
worlds, no Fork World, no calibration data.
