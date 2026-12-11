#include <Arduino.h>
#include <FastAccelStepper.h>
#include <fcntl.h>
#include <pty.h>
#include <termios.h>
#include <poll.h>
#include <sys/stat.h>
#include <functional>
#define ARDUINOJSON_ENABLE_ARDUINO_STREAM 0
#include "../Main/Main.ino"

static const std::string STATE = getenv("REF_STATE") ? getenv("REF_STATE") : "/tmp/ref-host";    // PASTA COM O PTY, A NVS, A POSE DA MESA E AS FALHAS PEDIDAS
static const double DRIFT      = getenv("REF_DRIFT_PPM") ? atof(getenv("REF_DRIFT_PPM"))*1e-6 : 0.0;
static constexpr double TICK   = 2.5e-4;    // s DO PASSO DA FÍSICA DOS MOTORES E DOS ENCODERS
static constexpr double STEPS  = 40.0;      // PASSOS DO MOTOR POR GRAU
static constexpr double COUNT  = 0.018;     // GRAU POR BORDA DO ENCODER
static char** arguments;

std::atomic<int> PINS[40];


static std::string readFile(const std::string& path){
	std::ifstream file(path);
	std::stringstream buffer;
	buffer << file.rdbuf();
	std::string text = buffer.str();

	while(!text.empty() && isspace(text.back()))
		text.pop_back();

	return text;
}

static void writeFile(const std::string& path, const std::string& text){
	std::ofstream file(path);
	file << text;
}

static int64_t getMonotonic(){
	timespec now;
	clock_gettime(CLOCK_MONOTONIC, &now);
	return (int64_t) now.tv_sec*1000000 + now.tv_nsec/1000;
}

int64_t esp_timer_get_time(){
	static const int64_t origin = getMonotonic();
	return (int64_t) ((getMonotonic() - origin)*(1.0 + DRIFT)) + 1;
}


PtyPort::PtyPort(){
	if(getenv("REF_USB_FD")){
		fd = atoi(getenv("REF_USB_FD"));
		return;
	}

	int slave;
	char path[128];
	termios settings;

	if(openpty(&fd, &slave, path, nullptr, nullptr) != 0)
		exit(1);

	tcgetattr(slave, &settings);
	cfmakeraw(&settings);
	tcsetattr(slave, TCSANOW, &settings);
	fcntl(fd, F_SETFD, fcntl(fd, F_GETFD) & ~FD_CLOEXEC);
	setenv("REF_USB_FD", std::to_string(fd).c_str(), 1);
	mkdir(STATE.c_str(), 0755);
	writeFile(STATE + "/usb", path);
}

void PtyPort::pump(){
	pollfd request{fd, POLLIN, 0};

	while(poll(&request, 1, 0) > 0 && (request.revents & POLLIN)){
		uint8_t bytes[512];
		const ssize_t size = ::read(fd, bytes, sizeof(bytes));

		if(size <= 0)
			break;

		inbox.insert(inbox.end(), bytes, bytes + size);
	}
}

int PtyPort::available(){
	std::lock_guard<std::mutex> guard(lock);
	pump();
	return inbox.size();
}

int PtyPort::read(){
	std::lock_guard<std::mutex> guard(lock);
	pump();

	if(inbox.empty())
		return -1;

	const int value = inbox.front();
	inbox.pop_front();
	return value;
}

// O CONVERSOR USB DA PLACA NUNCA SEGURA A UART: SEM NINGUÉM LENDO NO PC, O QUE NÃO CABE SE PERDE
size_t PtyPort::write(const uint8_t* bytes, size_t size){
	size_t sent = 0;

	while(sent < size){
		pollfd request{fd, POLLOUT, 0};

		if(poll(&request, 1, 0) <= 0)
			break;

		const ssize_t count = ::write(fd, bytes + sent, size - sent);

		if(count <= 0)
			break;

		sent += count;
	}

	return size;
}

PtyPort Serial;


// UM EIXO DA MESA: O MOTOR, O ÂNGULO DE VERDADE (offset DO BOOT + O QUE O EIXO ANDOU), O ENCODER QUE O MEDE E OS DOIS FINS DE CURSO
struct Axis{
	const char* name;
	int stepPin, pinA, pinB, minPin, maxPin;
	double recoil;    // graus DO NÍVEL ATÉ O FIM DE CURSO MÁXIMO, OS MESMOS DO FIRMWARE
	double offset;    // graus DO NÍVEL ONDE A MESA ESTAVA AO LIGAR
	FastAccelStepper motor;
	long count = 0;
	uint64_t edges = 0;

	double get(){
		std::lock_guard<std::mutex> guard(motor.lock);
		return offset + motor.travel / STEPS;
	}
};

static Axis axes[2] = {{"pitch", 21, 27, 14, 33, 32, 40.0, 7.3}, {"roll", 18, 13, 4, 25, 26, 61.0, -4.1}};
static std::function<void()> handlers[40];


void attachInterruptArg(int pin, void (*handler)(void*), void* argument, int){
	handlers[pin] = [handler, argument]{ handler(argument); };
}

FastAccelStepper* FastAccelStepperEngine::stepperConnectToPin(int pin){
	for(Axis& axis : axes)
		if(axis.stepPin == pin)
			return &axis.motor;

	return nullptr;
}


// A QUADRATURA DE UMA CONTAGEM: 00 → 10 → 11 → 01 PARA CIMA, A ORDEM QUE O DECODIFICADOR DO FIRMWARE SOMA
static void setLevels(Axis& axis, long count){
	static const int LEVELS[4][2] = {{0, 0}, {1, 0}, {1, 1}, {0, 1}};
	const int phase = ((count % 4) + 4) % 4;
	PINS[axis.pinA] = LEVELS[phase][0];
	PINS[axis.pinB] = LEVELS[phase][1];
}

static void fire(int pin){
	if(handlers[pin])
		handlers[pin]();
}

// AS BORDAS ATÉ A CONTAGEM DO ÂNGULO, UMA INTERRUPÇÃO POR BORDA; bounce REPETE A BORDA (VAI E VOLTA), skip PERDE A INTERRUPÇÃO DE UMA BORDA E A SEGUINTE CHEGA COM A E B MUDADOS
static void spin(Axis& axis, const std::string& fault){
	const long wanted = lround(axis.get() / COUNT);

	if(fault == std::string("dead_") + axis.name)
		return;

	while(axis.count != wanted){
		const int direction = (wanted > axis.count) ? 1 : -1;
		const long next     = axis.count + direction;
		const bool lower    = ((((direction > 0) ? axis.count : next) % 4) + 4) % 4 % 2 == 0;
		const int pin       = lower ? axis.pinA : axis.pinB;
		axis.count = next;
		axis.edges++;
		setLevels(axis, axis.count);

		if(fault == "skip" && axis.edges % 997 == 0)
			continue;

		fire(pin);

		if(fault == "bounce" && axis.edges % 13 == 0){
			PINS[pin] = !PINS[pin];
			fire(pin);
			PINS[pin] = !PINS[pin];
			fire(pin);
		}
	}
}

// FIM DE CURSO NF: HIGH QUANDO O EIXO PASSA DELE OU QUANDO O ARQUIVO switch PEDE (FIO ROMPIDO)
static void press(Axis& axis, const std::string& forced){
	const double angle = axis.get();
	PINS[axis.maxPin] = angle >= axis.recoil || forced == std::string(axis.name) + "_max";
	PINS[axis.minPin] = angle <= -axis.recoil || forced == std::string(axis.name) + "_min";
}

// A FÍSICA DA MESA A 4 kHz: MOTORES, BORDAS DOS ENCODERS, FINS DE CURSO; AS FALHAS SÃO RELIDAS DOS ARQUIVOS A CADA 100 ms; truth GUARDA A POSE PARA OUTRO PROCESSO
static void simulate(){
	std::string encoder, forced, slip;
	FILE* truth = getenv("REF_TRUTH") ? fopen(getenv("REF_TRUTH"), "a") : nullptr;
	int64_t next = getMonotonic();

	for(uint64_t tick = 0;; tick++){
		if(tick % 400 == 0){
			encoder = readFile(STATE + "/encoder");
			forced  = readFile(STATE + "/switch");
			slip    = readFile(STATE + "/slip");
		}

		for(Axis& axis : axes){
			axis.motor.slip = (slip == axis.name) ? 0.9 : 1.0;
			axis.motor.update(TICK);
			spin(axis, encoder);
			press(axis, forced);
		}

		if(truth && tick % 4 == 0)
			fprintf(truth, "%.6f,%.6f,%.6f\n", getMonotonic()*1e-6, axes[0].get(), axes[1].get());

		if(truth && tick % 400 == 0)
			fflush(truth);

		next += (int64_t) (TICK*1e6);
		const int64_t wait = next - getMonotonic();

		if(wait > 0)
			usleep(wait);
	}
}


struct esp_timer{
	esp_timer_create_args_t args;
};

esp_err_t esp_timer_create(const esp_timer_create_args_t* args, esp_timer_handle_t* handle){
	*handle = new esp_timer{*args};
	return ESP_OK;
}

// O TIMER PERIÓDICO NO RELÓGIO DO ESP: COM DRIFT, O PERÍODO DE VERDADE SAI 1/(1+DRIFT) DO NOMINAL, COMO NUM CRISTAL FORA DE ESCALA
esp_err_t esp_timer_start_periodic(esp_timer_handle_t handle, uint64_t period){
	std::thread([handle, period]{
		int64_t next = esp_timer_get_time();

		while(true){
			next += period;

			while(esp_timer_get_time() < next)
				usleep(std::min<int64_t>(next - esp_timer_get_time(), 1000));

			handle->args.callback(handle->args.arg);
		}
	}).detach();

	return ESP_OK;
}


// REINICIAR É exec DO MESMO BINÁRIO: O PTY FICA, A MEMÓRIA RECOMEÇA, E A MESA CONTINUA ONDE PAROU
void EspClass::restart(){
	writeFile(STATE + "/pose", std::to_string(axes[0].get()) + " " + std::to_string(axes[1].get()));
	fprintf(stderr, "[esp] restart\n");
	char path[512];
	const ssize_t size = readlink("/proc/self/exe", path, sizeof(path) - 1);
	path[std::max<ssize_t>(size, 0)] = 0;
	execv(path, arguments);
	_exit(1);
}

EspClass ESP;


std::string Preferences::getPath(const char* key) const {
	return STATE + "/nvs_" + space + "_" + key;
}

bool Preferences::remove(const char* key){
	return unlink(getPath(key).c_str()) == 0;
}

bool Preferences::isKey(const char* key){
	return access(getPath(key).c_str(), F_OK) == 0;
}

size_t Preferences::putBytes(const char* key, const void* value, size_t size){
	std::ofstream file(getPath(key), std::ios::binary);
	file.write((const char*) value, size);
	return size;
}

size_t Preferences::getBytes(const char* key, void* value, size_t size){
	std::ifstream file(getPath(key), std::ios::binary);

	if(!file)
		return 0;

	file.read((char*) value, size);
	return file.gcount();
}

size_t Preferences::getBytesLength(const char* key){
	std::ifstream file(getPath(key), std::ios::binary | std::ios::ate);
	return file ? (size_t) file.tellg() : 0;
}

String Preferences::getString(const char* key, const String& fallback){
	std::ifstream file(getPath(key), std::ios::binary);

	if(!file)
		return fallback;

	std::stringstream buffer;
	buffer << file.rdbuf();
	std::string text = buffer.str();

	if(!text.empty() && text.back() == 0)
		text.pop_back();

	return String(text);
}


int main(int, char** argv){
	arguments = argv;
	const std::string pose = readFile(STATE + "/pose");

	if(!pose.empty())
		sscanf(pose.c_str(), "%lf %lf", &axes[0].offset, &axes[1].offset);

	for(Axis& axis : axes){
		axis.count = lround(axis.get() / COUNT);
		setLevels(axis, axis.count);
		press(axis, "");
	}

	setup();
	std::thread(simulate).detach();    // DEPOIS DO setup: AS INTERRUPÇÕES JÁ ESTÃO LIGADAS QUANDO A PRIMEIRA BORDA CHEGA

	while(true){
		loop();
		usleep(50);
	}
}
