#ifndef MOTION_H
#define MOTION_H
#include "esp_timer.h"
#include "motor/index.h"


// O ENSAIO DA MESA: $motion_start! ZERA O PROGRAMA (STILL s PARADA, DEPOIS PITCH, ROLL E REPOUSO EM CICLO), $motion_stop! VOLTA AO NÍVEL E ESPERA
template <typename Parent> class Motion{
  private:
	static constexpr uint8_t PITCH_STEP = 21;
	static constexpr uint8_t PITCH_DIR  = 22;
	static constexpr uint8_t PITCH_MIN  = 33;
	static constexpr uint8_t PITCH_MAX  = 32;
	static constexpr uint8_t ROLL_STEP  = 18;
	static constexpr uint8_t ROLL_DIR   = 19;
	static constexpr uint8_t ROLL_MIN   = 25;
	static constexpr uint8_t ROLL_MAX   = 26;

	static constexpr float PITCH_RECOIL = 40.0f;            // graus DO FIM DE CURSO MÁXIMO ATÉ O NÍVEL
	static constexpr float ROLL_RECOIL  = 61.0f;
	static constexpr float AMPLITUDE    = 15.0f;            // graus
	static constexpr float FREQUENCY    = 0.3f;             // Hz
	static constexpr float RAMP         = 2.0f;             // s DO ENVELOPE EM COSSENO NAS DUAS PONTAS DE CADA ETAPA
	static constexpr int64_t STILL      = 20*1000000LL;     // us PARADA DEPOIS DO $motion_start!: O TRECHO static DA CALIBRAÇÃO
	static constexpr int64_t STAGE      = 100*1000000LL;    // us DE CADA ETAPA DO CICLO: PITCH, ROLL E REPOUSO

	Parent* device;
	FastAccelStepperEngine engine;
	int64_t startTime = 0;
	bool homing  = false;
	bool failed  = false;

	void brake(){
		pitch.stop();
		roll.stop();
	}

	// ROLL PRIMEIRO E DEPOIS PITCH, COMO NA MESA ANTIGA; OS DOIS NO NÍVEL ZERAM OS ENCODERS
	void handleHoming(){
		if(roll.phase == Motor::READY && pitch.phase == Motor::WAITING)
			pitch.home();

		if(!ready())
			return;

		homing = false;
		device->sensors.reset();
		notice = "$HOMED!";
	}

	void handleFault(){
		brake();
		running = false;
		homing  = false;

		if(failed)
			return;

		failed = true;
		notice = (pitch.phase == Motor::FAULT) ? "$FAULT:pitch!" : "$FAULT:roll!";
	}

  public:
	static constexpr const char* STAGES[7] = {"idle", "homing", "still", "pitch", "roll", "rest", "fault"};    // NA ORDEM DOS *_STAGE DE constants.h

	Motor pitch = Motor(&engine, PITCH_STEP, PITCH_DIR, PITCH_MIN, PITCH_MAX, PITCH_RECOIL);
	Motor roll  = Motor(&engine, ROLL_STEP, ROLL_DIR, ROLL_MIN, ROLL_MAX, ROLL_RECOIL);
	bool running = false;
	const char* notice = nullptr;    // O EVENTO QUE A TELEMETRIA ENVIA NA PRÓXIMA PASSADA: $HOMED! OU $FAULT:eixo!

	Motion(Parent* dev):
		device(dev){}

	void setup(){
		engine.init();
		pitch.setup();
		roll.setup();
		home();
	}

	// FORA DO PROGRAMA, NOS STILL s E NO REPOUSO OS ALVOS SÃO 0: O $motion_stop! VOLTA AO NÍVEL SEM TRAVAR O LAÇO
	void handle(){
		pitch.handle();
		roll.handle();

		if(pitch.phase == Motor::FAULT || roll.phase == Motor::FAULT)
			return handleFault();

		if(homing)
			return handleHoming();

		const byte stage = getStage();
		const float t    = getLocal();
		pitch.target = (stage == PITCH_STAGE) ? getAngle(t) : 0.0f;
		roll.target  = (stage == ROLL_STAGE)  ? getAngle(t) : 0.0f;
	}

	bool start(){
		if(!ready())
			return false;

		startTime = esp_timer_get_time();
		running   = true;
		return true;
	}

	void stop(){
		running = false;
	}

	void home(){
		running = false;
		homing  = true;
		failed  = false;
		pitch.phase = Motor::WAITING;
		roll.home();
	}

	void reset(){
		pitch.reset();
		roll.reset();
	}

	bool ready() const {
		return pitch.phase == Motor::READY && roll.phase == Motor::READY;
	}

	byte getStage() const {
		if(pitch.phase == Motor::FAULT || roll.phase == Motor::FAULT)
			return FAULT_STAGE;

		if(homing)
			return HOMING_STAGE;

		if(!running)
			return IDLE_STAGE;

		const int64_t elapsed = esp_timer_get_time() - startTime - STILL;
		return (elapsed < 0) ? STILL_STAGE : PITCH_STAGE + (elapsed / STAGE) % 3;
	}

	// s DESDE O $motion_start!, 0 FORA DO PROGRAMA
	float getElapsed() const {
		return running ? (esp_timer_get_time() - startTime) * 1e-6f : 0.0f;
	}

	// s DENTRO DA ETAPA ATUAL: A CONTA EM us INTEIROS, PARA A FASE DA SENOIDE NÃO PERDER RESOLUÇÃO EM HORAS DE ENSAIO
	float getLocal() const {
		const int64_t elapsed = esp_timer_get_time() - startTime - STILL;
		return (elapsed < 0) ? 0.0f : (elapsed % STAGE) * 1e-6f;
	}

	// SENOIDE COM ENVELOPE EM COSSENO PARA PARTIR E CHEGAR EM 0 SEM TRANCO
	float getAngle(float t) const {
		const float duration = STAGE * 1e-6f;
		const float edge     = min(t, duration - t);
		const float envelope = (edge < RAMP) ? 0.5f*(1 - cosf(PI*edge/RAMP)) : 1.0f;
		return AMPLITUDE * envelope * sinf(2*PI*FREQUENCY*t);
	}
};

#endif
