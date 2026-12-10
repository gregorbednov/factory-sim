// Built into the pinned runtime by the Factory-Sim adapter.
package runtime

// FactoryLogicErrors reads the same counters and messages as the acceptance
// scheduler, in task order, without copying the scan statistics and histories.
func (r *Runtime) FactoryLogicErrors() (uint64, string) {
	r.mu.Lock()
	total, last := r.stats.LogicErrors, r.stats.LastError
	r.mu.Unlock()
	for _, task := range r.tasks {
		task.mu.Lock()
		total += task.stats.LogicErrors
		if task.stats.LastError != "" {
			last = task.stats.LastError
		}
		task.mu.Unlock()
	}
	return total, last
}
