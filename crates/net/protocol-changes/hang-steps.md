# Hang steps

`Posture::hang` (a rule's `start_hang`) gains its step's tuning — `step_rise`, `step_time`, `step_rest`, `step_time_down` — and its step's state — `step_left`, `step_dir`. The W and S keys now run a hang in discrete steps, as v21's FluidUp and FluidDown stepped: one press runs one step's burst of `step_rise` over the step's time (`step_time_down` going down), then `step_rest` of stillness before the next press runs another — rather than one continuous speed for as long as the key is held. The A and D slide along the edge is unchanged.
