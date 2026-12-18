// Built into the pinned Nautilus runtime by Factory Sim.
package runtime

import (
	"strconv"

	"github.com/joyautomation/nautilus/lang/ir"
)

type WatchVariable struct {
	Name  string `json:"name"`
	Kind  string `json:"kind"`
	Value string `json:"value"`
}

// WatchLocals returns a read-only, ordered view of retained scalar locals and
// scalar pins on top-level function block instances. Scratch slots and private
// FB implementation fields are omitted.
func (p *Program) WatchLocals() []WatchVariable {
	p.mu.Lock()
	defer p.mu.Unlock()
	result := []WatchVariable{}
	for i, slot := range p.prog.Slots {
		if slot.Kind != ir.VarLocal || slot.Temp {
			continue
		}
		value := p.frame.Slots[i]
		if value.FB == nil {
			result = appendWatchScalar(result, slot.Name, slot.Type, value)
			continue
		}
		def := value.FB.Def
		pins := len(def.Inputs) + len(def.Outputs) + len(def.InOuts)
		for j, pin := range def.AllSlots()[:pins] {
			result = appendWatchScalar(result, slot.Name+"."+pin.Name, pin.Type, value.FB.Slots[j])
		}
	}
	return result
}

func appendWatchScalar(result []WatchVariable, name string, kind *ir.Type, value ir.Value) []WatchVariable {
	var text string
	switch value.Kind {
	case ir.TypeBool:
		if value.B {
			text = "TRUE"
		} else {
			text = "FALSE"
		}
	case ir.TypeInt:
		switch {
		case value.S != "":
			text = value.S
		case kind != nil && (kind.Name == "ULINT" || kind.Name == "LWORD"):
			text = strconv.FormatUint(uint64(value.I), 10)
		default:
			text = strconv.FormatInt(value.I, 10)
		}
	case ir.TypeReal:
		bits := 64
		if kind != nil && kind.String() == "REAL" {
			bits = 32
		}
		text = strconv.FormatFloat(value.F, 'g', -1, bits)
	case ir.TypeTime:
		text = strconv.FormatInt(value.I, 10) + " ms"
	case ir.TypeString:
		text = strconv.Quote(value.S)
	default:
		return result
	}
	return append(result, WatchVariable{Name: name, Kind: kind.String(), Value: text})
}
