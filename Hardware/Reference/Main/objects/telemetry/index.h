#ifndef TELEMETRY_H
#define TELEMETRY_H
#include "serial/index.h"
#include "protocol/index.h"
#include "streamer/index.h"
#include <Arduino.h>

#define CMD_MAX_SIZE 256


// COMANDO, RESPOSTA, EVENTO DA MESA E STREAM NA MESMA PORTA, UM DE CADA VEZ: NENHUMA LINHA ENTRA NO MEIO DE OUTRA
template <typename Parent> class Telemetry{
  private:
	Parent* device;

  public:
	NextSerial<CMD_MAX_SIZE> serial;
	Protocol<Parent> protocol;
	Streamer<Parent> streamer;
	Text<64> response;

	Telemetry(Parent* dev):
		device(dev),
		protocol(dev),
		streamer(dev){}

	void setup(){
		serial.setup();
		streamer.setup();
		response.reset();
	}

	void handle(){
		serial.listen();

		if(serial.available)
			protocol.check();

		if(response.length() > 0)
			event(response.get());

		if(device->motion.notice)
			event(device->motion.notice);

		device->motion.notice = nullptr;
		streamer.handle();
		serial.reset();
	}

	void event(const char* value){
		serial.send(value, true);
		response.reset();
	}
};

#endif
