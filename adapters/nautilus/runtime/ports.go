// Built into the pinned runtime by the Factory-Sim adapter.
package runtime

import (
	"fmt"

	"github.com/joyautomation/nautilus/lang/ir"
)

type factoryPort struct {
	name string
	tag  *tagVal
	kind ir.TypeKind
}

// FactoryPortImage binds whole scalar tags for a driverless embedded runtime.
// Tags allocates each tagVal once and keeps it in vals for the store's lifetime.
// The embedded caller serializes scan and input/output operations.
type FactoryPortImage struct {
	runtime *Runtime
	tags    *Tags
	inputs  []factoryPort
	outputs []factoryPort
	staged  []ir.Value
}

func (r *Runtime) BindFactoryPortImage(inputs, outputs []string) (*FactoryPortImage, error) {
	if r.driver != nil {
		return nil, fmt.Errorf("Factory Sim port image requires a driverless runtime")
	}
	tags := r.tags
	tags.mu.RLock()
	defer tags.mu.RUnlock()

	bind := func(names []string) ([]factoryPort, error) {
		ports := make([]factoryPort, 0, len(names))
		for _, name := range names {
			tag, canonical, ok := tags.lookupLocked(name)
			if !ok {
				return nil, fmt.Errorf("unknown Factory Sim tag %s", name)
			}
			switch tag.v.Kind {
			case ir.TypeBool, ir.TypeInt, ir.TypeReal, ir.TypeTime:
				ports = append(ports, factoryPort{name: canonical, tag: tag, kind: tag.v.Kind})
			default:
				return nil, fmt.Errorf("Factory Sim tag %s must be a scalar", name)
			}
		}
		return ports, nil
	}
	in, err := bind(inputs)
	if err != nil {
		return nil, err
	}
	out, err := bind(outputs)
	if err != nil {
		return nil, err
	}
	return &FactoryPortImage{runtime: r, tags: tags, inputs: in, outputs: out, staged: make([]ir.Value, len(in))}, nil
}

// PublishInputs validates the complete delivery and then writes it under one
// store lock, using the same write generations as the normal driver path.
func (image *FactoryPortImage) PublishInputs(values []any, mainDue bool) error {
	if len(values) != len(image.inputs) {
		return fmt.Errorf("incorrect Factory Sim input count")
	}
	for i, port := range image.inputs {
		v, ok := irValue(values[i])
		if !ok || v.Kind != port.kind {
			return fmt.Errorf("incorrect type for Factory Sim input %s", port.name)
		}
		image.staged[i] = v
	}
	tags := image.tags
	tags.mu.Lock()
	defer tags.mu.Unlock()
	for i, port := range image.inputs {
		tag, value := port.tag, image.staged[i]
		if tag.owned || tag.substituted || tag.forced {
			tags.writeLocked(port.name, value)
		} else {
			tags.storeLocked(port.name, tag, value)
		}
	}
	if mainDue {
		image.runtime.readOK.Store(true)
	}
	return nil
}

// SampleOutputs copies a consistent snapshot under one lock. Like ReadPath it
// returns the stored scalar even when a tag's next driver push is held.
func (image *FactoryPortImage) SampleOutputs(dst []any) error {
	if len(dst) != len(image.outputs) {
		return fmt.Errorf("incorrect Factory Sim output count")
	}
	image.tags.mu.RLock()
	defer image.tags.mu.RUnlock()
	for i, port := range image.outputs {
		dst[i] = plainLeaf(port.tag.v)
	}
	return nil
}
