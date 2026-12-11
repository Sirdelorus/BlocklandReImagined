# Hang facing

`Posture::hang` (a rule's `start_hang`) gains `facing`, the body's yaw at the grab, which the hang holds for its whole run: the body turns to the look it grabbed with — v21's FluidLedgeHang pinned its transform's rotation from the grab's forward vector (`setTransform(%pos SPC %rot)`) — instead of snapping to the wall's normal every tick, and the look does not turn it mid-hang (the climb camera circles the body). v21 grid-snapped that heading to the nearest cardinal for its body-axis slide; this slide runs along the ledge's edge, so the raw look is kept.
