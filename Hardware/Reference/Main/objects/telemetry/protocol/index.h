#ifndef PROTOCOL_H
#define PROTOCOL_H
#include <Arduino.h>
#include <ArduinoJson.h>


// OS COMANDOS DA MESA NA GRAMÁTICA DO IMU ($comando!, CF:/CS:/ID:, MICRS): O MESMO TERMINAL E O MESMO APP CONVERSAM COM OS DOIS
template <typename Parent> class Protocol{
  private:
	Parent* device;

  public:
	static constexpr float FOLLOWING = 1.0f;    // graus ENTRE O ENCODER E O PASSO DO MOTOR: ACIMA DISSO, PASSO PERDIDO OU ENCODER SOLTO

	Protocol(Parent* dev):
		device(dev){}

	void check(){
		auto& command = device->telemetry.serial.command;

		if(command.contains("MICRS"))
			return device->reset();

		if(command.contains("CS:"))
			return handleConfig(false);

		if(command.contains("D:"))
			return handleID();

		if(command.contains("F:"))
			return handleConfig(true);

		if(command.contains("stream_start"))
			return device->telemetry.streamer.set(true);

		if(command.contains("stream_stop"))
			return device->telemetry.streamer.set(false);

		if(command.contains("motion_start"))
			return handleStart();

		if(command.contains("motion_stop")){
			device->motion.stop();
			return device->telemetry.response.set("$OK:motion_stop!");
		}

		if(command.contains("encoder_reset"))
			return handleZero();

		if(command.contains("home")){
			device->motion.home();
			return device->telemetry.response.set("$OK:home!");
		}

		if(command.contains("status"))
			return handleStatus();

		if(command.contains("check_sensor"))
			return device->telemetry.response.set(isWorking() ? "OK" : "NOT WORKING");

		if(command.contains("firmware"))
			return device->telemetry.response.set(device->firmware);

		if(command.contains("ackoneledge"))
			return device->telemetry.response.set("$MICACK!");

		if(command.contains("settings"))
			return device->telemetry.serial.send(device->settings.params.toString());

		if(command.contains("$ERASE!")){
			device->settings.erase();
			restart("$ERASED!");
		}
	}

	void handleStart(){
		if(device->motion.start())
			return device->telemetry.response.set("$OK:motion_start!");

		device->telemetry.response.set("$ERROR:" + String(device->motion.STAGES[device->motion.getStage()]) + "!");    // homing OU fault: A MESA AINDA NÃO SABE ONDE É O NÍVEL
	}

	void handleZero(){
		if(device->motion.running || !device->motion.ready())
			return device->telemetry.response.set("$ERROR:" + String(device->motion.running ? "running" : device->motion.STAGES[device->motion.getStage()]) + "!");

		device->motion.reset();
		device->sensors.reset();
		device->telemetry.response.set("$OK:encoder_reset!");
	}

	void handleID(){
		const auto& command = device->telemetry.serial.command;
		const int start = command.find(':');
		const int end   = command.find('$');

		if(start == -1 || end == -1)
			return device->telemetry.response.set("ERROR");

		auto key   = command.substring(start+1, end);
		auto value = device->settings.template get<String>(key.get());

		if(value.length() == 0)
			return device->telemetry.response.set("ERROR");

		device->telemetry.response.set("$" + value + "!");
	}

	// CF:chave$valor! GRAVA E REINICIA; CS:chave$valor! SO GRAVA, PARA VARIAS CONFIGURACOES VALEREM NUM REINICIO SO (MICRS)
	void handleConfig(const bool reboot){
		const auto& command = device->telemetry.serial.command;
		const int start = command.find(':');
		const int mid   = command.find('$');
		const int end   = command.find('!');

		if(start == -1 || mid == -1 || end == -1)
			return device->telemetry.response.set("NONE");

		auto key   = command.substring(start+1, mid);
		auto value = command.substring(mid+1, end);

		device->settings.params.set(key.get(), value.get());
		device->settings.save();

		if(reboot)
			return restart((key.toString() + " set to " + value.toString()).c_str());

		device->telemetry.response.set("$OK:" + key.toString() + "=" + value.toString() + "!");
	}

	// O ENCODER ACOMPANHA O PASSO DO MOTOR: SEM HOMING, COM FALHA OU COM OS DOIS DIVERGINDO, A REFERÊNCIA NÃO VALE
	bool isWorking() const {
		const float pitch = fabsf(device->sensors.pitch.get() - device->motion.pitch.get());
		const float roll  = fabsf(device->sensors.roll.get() - device->motion.roll.get());
		return device->motion.ready() && pitch <= FOLLOWING && roll <= FOLLOWING;
	}

	// RETRATO DA MESA PARA O APP: IDENTIDADE, STREAM, ETAPA DO PROGRAMA, ENCODERS CONTRA MOTORES E FINS DE CURSO; SEM CHAVE pitch NA RAIZ, QUE O APP LERIA COMO AMOSTRA
	void handleStatus(){
		const auto& sensors  = device->sensors;
		const auto& motion   = device->motion;
		const auto& streamer = device->telemetry.streamer;
		JsonDocument doc;

		doc["device"]     = "reference";
		doc["id"]         = device->id.get();
		doc["firmware"]   = device->firmware;
		doc["baud"]       = BAUD;
		doc["protocol"]   = streamer.protocol;
		doc["frequency"]  = RATE / streamer.divider;
		doc["autostream"] = streamer.autostart;
		doc["streaming"]  = streamer.active;
		doc["stage"]      = motion.STAGES[motion.getStage()];
		doc["elapsed"]    = motion.getElapsed();
		doc["homed"]      = motion.ready();
		doc["working"]    = isWorking();
		doc["samples"]    = sensors.count.load();
		doc["lost"]       = sensors.lost.load();
		doc["uptime"]     = esp_timer_get_time() * 1e-6f;

		const float values[3][2] = {{sensors.pitch.get(), sensors.roll.get()}, {motion.pitch.get(), motion.roll.get()}, {motion.pitch.target, motion.roll.target}};
		const char* names[3]     = {"angles", "motor", "target"};    // [PITCH, ROLL]: O ENCODER, O PASSO DO MOTOR E O ALVO DO PROGRAMA

		for(int i = 0; i < 3; i++){
			JsonArray pair = doc[names[i]].to<JsonArray>();
			pair.add(values[i][0]);
			pair.add(values[i][1]);
		}

		JsonArray errors = doc["errors"].to<JsonArray>();
		errors.add(sensors.pitch.errors);
		errors.add(sensors.roll.errors);

		JsonArray switches = doc["switches"].to<JsonArray>();    // PITCH MÍN, PITCH MÁX, ROLL MÍN, ROLL MÁX
		switches.add((int) motion.pitch.getSwitch(false));
		switches.add((int) motion.pitch.getSwitch(true));
		switches.add((int) motion.roll.getSwitch(false));
		switches.add((int) motion.roll.getSwitch(true));

		String output;
		serializeJson(doc, output);
		device->telemetry.serial.send(output);
	}

	// A RESPOSTA SAI ANTES DO REINICIO: SEM ELA O APP NAO SABE SE O COMANDO CHEGOU
	void restart(const char* message){
		device->motion.pitch.stop();
		device->motion.roll.stop();
		device->telemetry.serial.send(message);
		Serial.flush();
		delay(100);
		device->reset();
	}
};

#endif
