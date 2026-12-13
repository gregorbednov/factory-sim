// Built into the pinned Nautilus runtime by Factory Sim.
package runtime

import (
	"time"

	"github.com/joyautomation/nautilus/lang/ir"
	"github.com/joyautomation/nautilus/lang/st"
)

// PreparedPLC holds a lowered program and metadata used to create independent
// program instances. The bridge keeps one definition per source in a fixed
// resource configuration (including the programs visible as peers).
type PreparedPLC struct {
	source  string
	program *ir.Program
	written *map[string]bool
}

func PreparePLC(src string, opts st.LowerOpts) (*PreparedPLC, error) {
	program, err := lowerSource(src, opts)
	if err != nil {
		return nil, err
	}
	return &PreparedPLC{source: src, program: program, written: writtenOf(program)}, nil
}

func (d *PreparedPLC) NewProgram(opts st.LowerOpts) *Program {
	program := &Program{
		source: d.source, bootSource: d.source, prog: d.program, opts: opts,
		compiledAt: time.Now(),
	}
	// NewFrame may borrow backing storage from explicit initial values.
	// Clone composite values, including any nested FB instances, before a
	// writable scan. Keep only type and function definitions shared.
	program.frame = ir.NewFrame(d.program)
	for i, value := range program.frame.Slots {
		program.frame.Slots[i] = copyPreparedValue(value)
	}
	program.written.Store(d.written)
	return program
}

func copyPreparedValue(value ir.Value) ir.Value {
	switch value.Kind {
	case ir.TypeArray:
		if value.Arr != nil {
			values := make([]ir.Value, len(value.Arr))
			for i, item := range value.Arr {
				values[i] = copyPreparedValue(item)
			}
			value.Arr = values
		}
	case ir.TypeStruct:
		if value.Fld != nil {
			fields := make([]ir.Value, len(value.Fld))
			for i, item := range value.Fld {
				fields[i] = copyPreparedValue(item)
			}
			value.Fld = fields
		}
	case ir.TypeFB:
		if value.FB != nil {
			slots := make([]ir.Value, len(value.FB.Slots))
			for i, item := range value.FB.Slots {
				slots[i] = copyPreparedValue(item)
			}
			value.FB = &ir.FBInstance{Def: value.FB.Def, Slots: slots}
		}
	}
	return value
}
