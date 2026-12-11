#ifndef PROG_DEVICE_H
#define PROG_DEVICE_H
#include "esp_timer.h"
#include "../globals/constants.h"

#include "../utils/time/index.h"
#include "../utils/listener/index.h"
#include "../utils/json/index.h"
#include "../utils/text/index.h"

#include "settings/index.h"
#include "tasks/index.h"

#include "../objects/sensors/index.h"
#include "../objects/motion/index.h"
#include "../objects/telemetry/index.h"


class Device{
  public:
	const char* firmware;
	Text<13> id;    // 4 + 8 DIGITOS DO MAC MAIS O TERMINADOR
	Settings settings;
	Sensors sensors;

	Telemetry<Device> telemetry;
	Motion<Device> motion;
	Tasks<Device> tasks;

	Device(const char* version):
		firmware(version),
		telemetry(this),
		motion(this),
		tasks(this){}

	void setup(){
		char mac[sizeof(id.buffer)];
		snprintf(mac, sizeof(mac), "%04X%08lX", (uint16_t)(ESP.getEfuseMac() >> 32), (unsigned long)(uint32_t)ESP.getEfuseMac());
		id.set(mac);

		Serial.println("Device Started: " + id.toString());
		Serial.println("Firmware: " + String(firmware));
		settings.import();
		telemetry.setup();
		sensors.setup();
		motion.setup();
		Serial.println("Homing: roll e depois pitch ate o fim de curso, avisa quando os dois estiverem no nivel");
	}

	void reset(){
		ESP.restart();
	}
};

#endif
