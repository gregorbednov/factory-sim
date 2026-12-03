// ROS 2 Jazzy. One private lifecycle controller and one simulated hardware image per process.
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <iostream>
#include <regex>
#include <sstream>
#include <stdexcept>
#include <unordered_map>
#include <unistd.h>
#include <json/json.h>
#include <joint_trajectory_controller/joint_trajectory_controller.hpp>
#include <moveit/robot_model/robot_model.hpp>
#include <moveit/robot_state/robot_state.hpp>
#include <moveit/robot_trajectory/robot_trajectory.hpp>
#include <moveit/trajectory_processing/time_optimal_trajectory_generation.hpp>
#include <srdfdom/model.h>
#include <urdf/model.h>

using Trajectory = trajectory_msgs::msg::JointTrajectory;
using HWState = hardware_interface::StateInterface;
using HWCommand = hardware_interface::CommandInterface;
class Controller : public joint_trajectory_controller::JointTrajectoryController {
 public:
  using JointTrajectoryController::add_new_trajectory_msg;
};
void require(bool value, const std::string &message) {
  if (!value) throw std::runtime_error(message);
}
Json::Value parse(const std::string &line) {
  std::istringstream input(line);
  Json::Value value;
  input >> value;
  return value;
}
class Adapter {
 public:
  explicit Adapter(const Json::Value &hello) {
    require(hello["abi"].asInt()==1 && hello["op"].asString()=="initialize","expected Factory ABI 1");
    tick_ns=hello["step_ns"].asInt64();
    period_ns=tick_ns*hello["period_ticks"].asInt64();
    require(period_ns>0 && 1000000000LL%period_ns==0,"ROS controller requires an integral update frequency");
    const auto text=hello["model_urdf"].asString();
    auto description=std::make_shared<urdf::Model>();
    require(description->initString(text),"invalid planning URDF");
    const std::regex safe_name("[A-Za-z_][A-Za-z0-9_./-]*");
    require(std::regex_match(description->getName(),safe_name),"unsupported robot name");
    std::ostringstream semantics;
    semantics<<"<robot name=\""<<description->getName()<<"\"><group name=\"axes\">";
    for (const auto &axis:hello["axes"]) {
      const auto name=axis.asString();
      require(std::regex_match(name,safe_name),"unsupported axis name");
      axes.push_back(name);
      semantics<<"<joint name=\""<<name<<"\"/>";
    }
    semantics<<"</group></robot>";
    auto srdf=std::make_shared<srdf::Model>();
    require(srdf->initString(*description,semantics.str()),"invalid planning group");
    model=std::make_shared<moveit::core::RobotModel>(description,srdf);
    require(!axes.empty() && model->getJointModelGroup("axes"),"empty planning group");
    q.resize(axes.size()); dq.resize(axes.size()); reference.resize(axes.size());
    controller_interface::ControllerInterfaceParams params;
    params.controller_name="factory_jtc";
    params.robot_description=text;
    params.controller_manager_update_rate=params.update_rate=1000000000LL/period_ns;
    params.node_options.enable_rosout(false).parameter_overrides({
      rclcpp::Parameter("joints",axes),
      rclcpp::Parameter("command_interfaces",std::vector<std::string>{"position"}),
      rclcpp::Parameter("state_interfaces",std::vector<std::string>{"position","velocity"}),
      rclcpp::Parameter("allow_partial_joints_goal",false)});
    require(controller.init(params)==controller_interface::return_type::OK,"JTC initialization failed");
    require(controller.configure().label()=="inactive","JTC configuration failed");
    std::vector<hardware_interface::LoanedStateInterface> inputs;
    std::vector<hardware_interface::LoanedCommandInterface> outputs;
    for (size_t i=0;i<axes.size();++i) {
      auto pos=std::make_shared<HWState>(axes[i],"position",&q[i]);
      auto vel=std::make_shared<HWState>(axes[i],"velocity",&dq[i]);
      auto cmd=std::make_shared<HWCommand>(axes[i],"position",&reference[i]);
      inputs.emplace_back(pos,nullptr); inputs.emplace_back(vel,nullptr); outputs.emplace_back(cmd,nullptr);
      states.push_back(pos); states.push_back(vel); commands.push_back(cmd);
    }
    controller.assign_interfaces(std::move(outputs),std::move(inputs));
    require(controller.get_node()->activate().label()=="active","JTC activation failed");
  }
  Json::Value drive(const Json::Value &msg) {
    const rclcpp::Time now(msg["tick"].asInt64()*tick_ns,RCL_ROS_TIME);
    const double speed=msg["speed"].asDouble(), acc=msg["acceleration"].asDouble();
    for (size_t i=0;i<axes.size();++i) {
      q[i]=msg["positions"][axes[i]].asDouble();
      dq[i]=msg["velocities"][axes[i]].asDouble();
    }
    if (msg["step"].asInt64()!=prior) {
      prior=msg["step"].asInt64();
      moveit::core::RobotState start(model);
      start.setToDefaultValues();
      for(size_t i=0;i<axes.size();++i) start.setVariablePosition(axes[i],q[i]);
      moveit::core::RobotState finish(start);
      std::unordered_map<std::string,double> vmax,amax;
      for(const auto &name:axes) {
        if(msg["targets"].isMember(name)) finish.setVariablePosition(name,msg["targets"][name].asDouble());
        vmax[name]=speed; amax[name]=acc;
      }
      require(finish.satisfiesBounds(),"MoveIt joint bounds exceeded");
      robot_trajectory::RobotTrajectory trajectory(model,"axes");
      trajectory.addSuffixWayPoint(start,0.);
      trajectory.addSuffixWayPoint(finish,0.);
      trajectory_processing::TimeOptimalTrajectoryGeneration timing(0.001,period_ns*1e-9);
      require(timing.computeTimeStamps(trajectory,vmax,amax),"MoveIt timing failed");
      moveit_msgs::msg::RobotTrajectory planned;
      trajectory.getRobotTrajectoryMsg(planned);
      auto path=std::make_shared<Trajectory>(std::move(planned.joint_trajectory));
      path->header.stamp=now;
      controller.add_new_trajectory_msg(path);
    }
    require(controller.update(now,rclcpp::Duration::from_nanoseconds(period_ns))==controller_interface::return_type::OK,"JTC update failed");
    const double dt=period_ns*1e-9;
    Json::Value out;
    for(size_t i=0;i<axes.size();++i) {
      if(!msg["targets"].isMember(axes[i])) continue;
      const double err=reference[i]-q[i];
      const double desired=std::abs(err)<=msg["tolerance"].asDouble()?0.:
        std::copysign(std::min({speed,std::sqrt(2*acc*std::abs(err)),std::abs(err)/dt}),err);
      out["velocities"][axes[i]]=dq[i]+std::clamp(desired-dq[i],-acc*dt,acc*dt);
    }
    return out;
  }
 private:
  std::vector<std::string> axes;
  std::vector<double> q,dq,reference;
  std::vector<HWState::SharedPtr> states;
  std::vector<HWCommand::SharedPtr> commands;
  moveit::core::RobotModelPtr model;
  Controller controller;
  int64_t prior=-1, tick_ns=0, period_ns=0;
};
int main(int argc,char **argv) {
  FILE *reply=fdopen(dup(STDOUT_FILENO),"w");
  if(!reply || dup2(STDERR_FILENO,STDOUT_FILENO)<0) return 1;
  auto send=[reply](const Json::Value &obj) {
    Json::StreamWriterBuilder writer; writer["indentation"]="";
    std::fprintf(reply,"%s\n",Json::writeString(writer,obj).c_str()); std::fflush(reply);
  };
  try {
    // The worker is controlled through pipes. Remote DDS discovery is unnecessary.
    setenv("ROS_AUTOMATIC_DISCOVERY_RANGE","OFF",1);
    setenv("ROS_LOG_DIR","/tmp",0);
    rclcpp::init(argc,argv);
    std::string line;
    if(!std::getline(std::cin,line)) return 0;
    Adapter adapter(parse(line));
    Json::Value hello;
    hello["abi"]=1; hello["version"]="ROS 2 Control JTC " JTC_RELEASE " / MoveIt " MOVEIT_RELEASE;
    for(const auto &c:{"external_clock","accelerated","independent_instances","reset_by_recreation"}) hello["capabilities"][c]=true;
    send(hello);
    while(std::getline(std::cin,line)) send(adapter.drive(parse(line)));
    rclcpp::shutdown();
  } catch(const std::exception &e) {Json::Value error;error["error"]=e.what();send(error);return 1;}
}
