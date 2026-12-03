#include <algorithm>
#include <fstream>
#include <set>
#include <utility>
#include <vector>
#include <gz/plugin/Register.hh>
#include <gz/sim/EntityComponentManager.hh>
#include <gz/sim/System.hh>
#include <gz/sim/components/Collision.hh>
#include <gz/sim/components/ContactSensorData.hh>
#include <sdf/Element.hh>

namespace factory {
namespace sim = gz::sim;
namespace comp = gz::sim::components;

// Record physical contact transitions after the solver completes each iteration.
// The worker reads the flushed records only after the blocking Server::Run returns.
class Contacts final : public sim::System, public sim::ISystemConfigure,
                       public sim::ISystemPreUpdate, public sim::ISystemPostUpdate {
 public:
  void Configure(const sim::Entity &, const std::shared_ptr<const sdf::Element> &sdf,
                 sim::EntityComponentManager &, sim::EventManager &) override {
    output.open(sdf->Get<std::string>("output"));
    output.exceptions(std::ios::badbit | std::ios::failbit);
    output << "ready\n" << std::flush;
  }

  void PreUpdate(const sim::UpdateInfo &, sim::EntityComponentManager &ecm) override {
    std::vector<sim::Entity> added;
    ecm.EachNew<comp::Collision>([&](const sim::Entity &id, const comp::Collision *) {
      added.push_back(id);
      return true;
    });
    for (auto id : added) {
      if (!ecm.Component<comp::ContactSensorData>(id))
        ecm.CreateComponent(id, comp::ContactSensorData());
    }
  }

  void PostUpdate(const sim::UpdateInfo &info, const sim::EntityComponentManager &ecm) override {
    if (info.paused) return;
    std::set<Pair> active;
    ecm.Each<comp::ContactSensorData>([&](const sim::Entity &, const comp::ContactSensorData *data) {
      for (const auto &c : data->Data().contact()) {
        const sim::Entity a = c.collision1().id(), b = c.collision2().id();
        if (a != b) active.emplace(std::min(a,b), std::max(a,b));
      }
      return true;
    });
    if (active != previous) {
      for (const auto &p : active) if (!previous.count(p)) write(info.iterations, 1, p);
      for (const auto &p : previous) if (!active.count(p)) write(info.iterations, 0, p);
      output.flush();
      previous = std::move(active);
    }
  }

 private:
  using Pair = std::pair<sim::Entity,sim::Entity>;
  void write(uint64_t tick, int begin, const Pair &p) {
    output << tick << ' ' << begin << ' ' << p.first << ' ' << p.second << '\n';
  }
  std::ofstream output;
  std::set<Pair> previous;
};
}  // namespace factory

GZ_ADD_PLUGIN(factory::Contacts, gz::sim::System, factory::Contacts::ISystemConfigure,
              factory::Contacts::ISystemPreUpdate, factory::Contacts::ISystemPostUpdate)
GZ_ADD_PLUGIN_ALIAS(factory::Contacts, "factory::Contacts")
