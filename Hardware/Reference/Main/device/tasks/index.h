#ifndef TASKS_H
#define TASKS_H
#include <Arduino.h>


// O LAÇO DA MESA NUM NÚCLEO SÓ: OS PASSOS SAEM POR HARDWARE (FastAccelStepper), OS ENCODERS POR INTERRUPÇÃO E A AMOSTRAGEM PELO TIMER, ENTÃO NADA AQUI PRECISA DE OUTRA TAREFA
template <typename Parent> class Tasks{
  private:
	Parent* device;

  public:
	Tasks(Parent* dev):
		device(dev){}

	void handle(){
		device->motion.handle();
		device->telemetry.handle();
	}
};

#endif
