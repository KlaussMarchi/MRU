#ifndef STREAMER_H
#define STREAMER_H
#include <Arduino.h>


// CADA LEITURA DOS ENCODERS SAI UMA VEZ, NA ORDEM, COM O INSTANTE DELA; frequency ABAIXO DE RATE ENVIA UMA A CADA divider LEITURAS
template <typename Parent> class Streamer{
  private:
	Parent* device;
	uint32_t index = 0;

  public:
	static constexpr const char* KEYS[3] = {"time", "pitch", "roll"};

	int64_t startTime = 0;
	uint32_t lines = 0;    // LINHAS ENVIADAS DESDE O BOOT
	bool active = false;
	bool autostart = false;
	byte protocol = LIST_PROTOCOL;
	int frequency = RATE;
	int divider = 1;

	Streamer(Parent* dev):
		device(dev){}

	void setup(){
		protocol  = device->settings.template get<byte>("protocol", LIST_PROTOCOL);
		frequency = constrain(device->settings.template get<int>("frequency", RATE), 1, RATE);
		divider   = max(1, (int) lround((float) RATE / frequency));
		autostart = device->settings.isEnabled("autostream");
		Serial.printf("Streamer: %s a %d Hz, %s\n", (protocol == JSON_PROTOCOL) ? "JSON" : "LIST", RATE / divider, autostart ? "transmite ao ligar" : "espera o comando de stream");

		if(autostart)
			set(true);
	}

	// LEITURA DE ANTES DO $stream_start! FICA DE FORA: O time DE CADA LINHA CONTA DO INÍCIO DO STREAM, COMO NO IMU
	void handle(){
		Sample sample;

		while(device->sensors.read(sample)){
			if(!active || sample.time < startTime || index++ % divider != 0)
				continue;

			const double values[3] = {(sample.time - startTime) * 1e-6, sample.pitch, sample.roll};
			(protocol == JSON_PROTOCOL) ? printJSON(values) : printList(values);
			lines++;
		}
	}

	void set(const bool state){
		if(active == state)
			return;

		startTime = esp_timer_get_time();
		index     = 0;
		active    = state;
	}

	void printJSON(const double* values){
		char buffer[96];
		const int n = snprintf(buffer, sizeof(buffer), "{\"%s\":%.3f,\"%s\":%.3f,\"%s\":%.3f}\n", KEYS[0], values[0], KEYS[1], values[1], KEYS[2], values[2]);
		Serial.write((const uint8_t*) buffer, n);    // A LINHA NUMA ESCRITA SO
	}

	void printList(const double* values){
		char buffer[64];
		const int n = snprintf(buffer, sizeof(buffer), "[%.3f,%.3f,%.3f]\n", values[0], values[1], values[2]);
		Serial.write((const uint8_t*) buffer, n);
	}
};

#endif
