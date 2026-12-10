// Built into the pinned runtime by the Factory-Sim adapter. The public runtime
// exposes a read-only locals view. Only the owning Program can set its frame.
package runtime

import (
	"fmt"

	"github.com/joyautomation/nautilus/lang/ir"
)

// InitializeLocal sets a writable scalar in a freshly created program.
func (p *Program) InitializeLocal(name string, value any) error {
	return p.initializeLocal(name, "", value)
}

func (p *Program) InitializeTypedLocal(name, declared string, value any) error {
	return p.initializeLocal(name, declared, value)
}

func (p *Program) initializeLocal(name, declared string, value any) error {
	p.mu.Lock()
	defer p.mu.Unlock()
	for i, slot := range p.prog.Slots {
		if slot.Name != name || slot.Kind != ir.VarLocal {
			continue
		}
		if slot.Temp || slot.Constant {
			return fmt.Errorf("cannot initialize temporary or constant %s", name)
		}
		if declared != "" && slot.Type.String() != declared {
			return fmt.Errorf("initial %s expects %s, ST declaration is %s", name, declared, slot.Type)
		}
		v, err := ir.SetFieldTypedStrict(p.frame.Slots[i], slot.Type, nil, value, name)
		if err != nil {
			return err
		}
		p.frame.Slots[i] = v
		return nil
	}
	return fmt.Errorf("unknown local %s", name)
}
