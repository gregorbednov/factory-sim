package runtime

// FactoryTimerFractionNs opts only Factory Sim's injected clock into
// sub-millisecond timer edges. The millisecond and fractional readings
// refer to the same instant because the adapter holds its clock during a scan.
func (v *scanView) FactoryTimerFractionNs() int64 {
	if clock, ok := v.store.clock.(interface{ FactoryTimerFractionNs() int64 }); ok {
		return clock.FactoryTimerFractionNs()
	}
	return 0
}
