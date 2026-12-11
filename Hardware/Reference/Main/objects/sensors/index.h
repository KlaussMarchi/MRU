#ifndef SENSORS_H
#define SENSORS_H
#include <Arduino.h>
#include <atomic>
#include "esp_timer.h"
#include "encoder/index.h"


struct Sample{
	int64_t time;    // us DO esp_timer NO INSTANTE DA LEITURA
	float pitch;
	float roll;
};


// OS DOIS ENCODERS LIDOS NO MESMO INSTANTE POR UM TIMER DO ESP A RATE Hz: A HORA DA AMOSTRA NÃO DEPENDE DO LAÇO, E A FILA GUARDA O QUE A SERIAL AINDA NÃO ENVIOU
class Sensors{
  private:
	static constexpr uint32_t SIZE = 64;    // AMOSTRAS NA FILA: 320 ms A 200 Hz
	static constexpr uint8_t PITCH_A = 27;
	static constexpr uint8_t PITCH_B = 14;
	static constexpr uint8_t ROLL_A  = 13;
	static constexpr uint8_t ROLL_B  = 4;
	static constexpr int PITCH_SIGN  = 1;    // -1 SE O ENCODER CONTAR AO CONTRÁRIO DE PROA PARA CIMA = PITCH POSITIVO
	static constexpr int ROLL_SIGN   = 1;    // -1 SE O ENCODER CONTAR AO CONTRÁRIO DE BORESTE PARA BAIXO = ROLL POSITIVO

	esp_timer_handle_t timer = nullptr;
	Sample queue[SIZE];
	std::atomic<uint32_t> head{0};
	std::atomic<uint32_t> tail{0};

	static void tick(void* self){
		static_cast<Sensors*>(self)->sample();
	}

	void sample(){
		const uint32_t next = head.load(std::memory_order_relaxed);
		count.fetch_add(1, std::memory_order_relaxed);

		if(next - tail.load(std::memory_order_acquire) >= SIZE){
			lost.fetch_add(1, std::memory_order_relaxed);
			return;
		}

		queue[next % SIZE] = {esp_timer_get_time(), pitch.get(), roll.get()};
		head.store(next + 1, std::memory_order_release);
	}

  public:
	Encoder pitch = Encoder(PITCH_A, PITCH_B, PITCH_SIGN);
	Encoder roll  = Encoder(ROLL_A, ROLL_B, ROLL_SIGN);
	std::atomic<uint32_t> count{0};    // LEITURAS DESDE O BOOT
	std::atomic<uint32_t> lost{0};     // LEITURAS QUE A FILA CHEIA DESCARTOU: A SERIAL NÃO DEU CONTA

	void setup(){
		pitch.setup();
		roll.setup();

		const esp_timer_create_args_t args = {.callback = tick, .arg = this, .dispatch_method = ESP_TIMER_TASK, .name = "encoders", .skip_unhandled_events = true};
		esp_timer_create(&args, &timer);
		esp_timer_start_periodic(timer, 1000000 / RATE);
		Serial.printf("Encoders: pitch A=%d B=%d, roll A=%d B=%d, %.3f graus por borda, %d Hz\n", PITCH_A, PITCH_B, ROLL_A, ROLL_B, Encoder::DEGREES, RATE);
	}

	bool read(Sample& sample){
		const uint32_t first = tail.load(std::memory_order_relaxed);

		if(first == head.load(std::memory_order_acquire))
			return false;

		sample = queue[first % SIZE];
		tail.store(first + 1, std::memory_order_release);
		return true;
	}

	void reset(){
		pitch.reset();
		roll.reset();
	}
};

#endif
