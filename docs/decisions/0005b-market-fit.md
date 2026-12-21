# P5 follow-up · Fit destination choice on training markets

Keep the original model as the default. An optional V2 profile changes two assumptions together. A trip away from home considers the other three airports with unequal destination weights. During holiday peaks, the intensity ceiling is the existing summer value of 135. There are no training observations for the holidays. The ceiling is a sensitivity assumption prompted by earlier errors. The paired ceiling-only control in the report measures the additional effect of weighting under this ceiling.

Use the original fitted opportunity rate and direct fare. Fit only one additional parameter, a shared exponent on two market residuals. Pool both directions because a purchase from home can lead to a later return. A household away from home still returns home. Neither DTW nor the unseen spoke gets a fitted weight. Their relative share can still move when other weights change.

Use the same addressed draw as V1. The original three equiprobable bands determine the coarse position and the quotient provides a finer position within the band. Equal weights reproduce every legacy destination draw. Store the two bounded integer weights in the history configuration, baseline identity and checkpoint. Older engine fingerprints are rejected at resume. Rebuild with the corresponding version before comparing different engines.

See the [comparison and limitations](../data-calibration.md#market-refit). The evaluation criteria and synthetic release label remain unchanged.
