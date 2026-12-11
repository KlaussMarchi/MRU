#ifndef ARDUINO_SHIM_H
#define ARDUINO_SHIM_H
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <fstream>
#include <mutex>
#include <sstream>
#include <string>
#include <thread>
#include <unistd.h>
#include <time.h>

using std::max;
using std::min;
using std::isnan;
using std::isfinite;

#define PI 3.1415926535897932384626433832795
#define HEX 16
#define DEC 10
#define HIGH 1
#define LOW 0
#define OUTPUT 1
#define INPUT_PULLUP 2
#define CHANGE 3
#define IRAM_ATTR
#define ESP32 1
#define constrain(x,a,b) ((x)<(a)?(a):((x)>(b)?(b):(x)))
#define ESP_OK 0

typedef uint8_t byte;
typedef int esp_err_t;


// O RELOGIO DO ESP COM O ERRO DO CRISTAL QUE REF_DRIFT_PPM PEDIR: CADA PLACA CONTA O TEMPO UM POUCO DIFERENTE DO PC
int64_t esp_timer_get_time();

inline unsigned long millis(){ return esp_timer_get_time()/1000; }
inline void delay(unsigned long ms){ usleep(ms*1000); }
inline void delayMicroseconds(unsigned us){ usleep(us); }
inline void pinMode(int, int){}
inline int digitalPinToInterrupt(int pin){ return pin; }

extern std::atomic<int> PINS[40];    // O NIVEL DE CADA GPIO, ESCRITO PELA MESA SIMULADA
inline int digitalRead(int pin){ return PINS[pin].load(); }
void attachInterruptArg(int pin, void (*handler)(void*), void* argument, int mode);


typedef void (*esp_timer_cb_t)(void* arg);
typedef enum {ESP_TIMER_TASK, ESP_TIMER_ISR} esp_timer_dispatch_t;
typedef struct esp_timer* esp_timer_handle_t;

struct esp_timer_create_args_t{
	esp_timer_cb_t callback;
	void* arg;
	esp_timer_dispatch_t dispatch_method;
	const char* name;
	bool skip_unhandled_events;
};

esp_err_t esp_timer_create(const esp_timer_create_args_t* args, esp_timer_handle_t* handle);
esp_err_t esp_timer_start_periodic(esp_timer_handle_t handle, uint64_t period);


// O String DO ARDUINO SOBRE std::string, SO COM O QUE O FIRMWARE USA
class String{
  public:
	std::string s;

	String(){}
	String(const char* text): s(text ? text : ""){}
	String(const std::string& text): s(text){}
	String(char letter): s(1, letter){}
	String(int value, int base = DEC){ format(value, base); }
	String(unsigned value, int base = DEC){ format(value, base); }
	String(long value, int base = DEC){ format(value, base); }
	String(unsigned long value, int base = DEC){ format(value, base); }
	String(float value, int digits = 2){ format(value, digits); }
	String(double value, int digits = 2){ format(value, digits); }

	void format(double value, int digits){
		char buffer[64];
		snprintf(buffer, sizeof(buffer), "%.*f", digits, value);
		s = buffer;
	}

	template<class T> void format(T value, int base){
		char buffer[64];
		snprintf(buffer, sizeof(buffer), (base == HEX) ? "%llx" : "%lld", (long long) value);
		s = buffer;
	}

	const char* c_str() const { return s.c_str(); }
	unsigned length() const { return s.size(); }
	bool isEmpty() const { return s.empty(); }
	long toInt() const { return atol(s.c_str()); }
	float toFloat() const { return atof(s.c_str()); }
	char charAt(unsigned i) const { return (i < s.size()) ? s[i] : 0; }
	char operator[](unsigned i) const { return charAt(i); }
	bool startsWith(const char* text) const { return s.rfind(text, 0) == 0; }
	bool reserve(unsigned size){ s.reserve(size); return true; }
	bool concat(const char* text, unsigned size){ s.append(text, size); return true; }
	bool concat(const char* text){ s.append(text); return true; }
	bool concat(char letter){ s.push_back(letter); return true; }
	String substring(unsigned a) const { return (a < s.size()) ? s.substr(a) : ""; }
	String substring(unsigned a, unsigned b) const { return (a < s.size()) ? s.substr(a, b - a) : ""; }
	String& operator+=(const String& other){ s += other.s; return *this; }
	String& operator+=(const char* other){ s += other; return *this; }
	String& operator+=(char other){ s += other; return *this; }
	bool operator==(const String& other) const { return s == other.s; }
	bool operator==(const char* other) const { return s == other; }
	bool operator!=(const char* other) const { return s != other; }

	int indexOf(char letter, unsigned from = 0) const {
		const auto position = s.find(letter, from);
		return (position == std::string::npos) ? -1 : position;
	}

	int indexOf(const char* text, unsigned from = 0) const {
		const auto position = s.find(text, from);
		return (position == std::string::npos) ? -1 : position;
	}

	void toLowerCase(){
		for(auto& letter : s)
			letter = tolower(letter);
	}

	void trim(){
		const auto first = s.find_first_not_of(" \t\r\n");
		const auto last  = s.find_last_not_of(" \t\r\n");
		s = (first == std::string::npos) ? "" : s.substr(first, last - first + 1);
	}
};

inline String operator+(const String& a, const String& b){ return String(a.s + b.s); }
inline String operator+(const String& a, const char* b){ return String(a.s + b); }
inline String operator+(const char* a, const String& b){ return String(std::string(a) + b.s); }


class Print{
  public:
	virtual ~Print(){}
	virtual size_t write(const uint8_t* bytes, size_t size) = 0;
	virtual size_t write(uint8_t letter){ return write(&letter, 1); }
	size_t write(const char* text){ return write((const uint8_t*) text, strlen(text)); }
	size_t write(const char* text, size_t size){ return write((const uint8_t*) text, size); }
	size_t print(const char* text){ return write(text); }
	size_t print(const String& text){ return write(text.c_str()); }
	size_t print(char letter){ return write((uint8_t) letter); }
	size_t print(int value){ return print(String(value)); }
	size_t print(float value){ return print(String(value)); }
	size_t println(){ return write("\r\n"); }
	size_t println(const char* text){ print(text); return println(); }
	size_t println(const String& text){ print(text); return println(); }
	size_t println(char letter){ print(letter); return println(); }
	size_t println(int value){ print(value); return println(); }

	size_t printf(const char* format, ...){
		char buffer[512];
		va_list args;
		va_start(args, format);
		const int size = vsnprintf(buffer, sizeof(buffer), format, args);
		va_end(args);
		return write((const uint8_t*) buffer, min(size, 511));
	}
};


class Stream : public Print{
  public:
	using Print::write;
	virtual int available() = 0;
	virtual int read() = 0;
};


// O Serial DA PLACA NUM PTY: O MASTER FICA ABERTO ATRAVES DO exec, COMO O CONVERSOR USB QUE NAO DESLIGA QUANDO O ESP REINICIA
class PtyPort : public Stream{
  private:
	std::deque<uint8_t> inbox;
	std::mutex lock;
	int fd = -1;
	void pump();

  public:
	using Print::write;
	PtyPort();
	int available() override;
	int read() override;
	size_t write(const uint8_t* bytes, size_t size) override;
	void setRxBufferSize(int){}
	void setTxBufferSize(int){}
	void begin(int){}
	void flush(){}
};


class EspClass{
  public:
	uint64_t getEfuseMac(){ return 0x00007C9EBD3A1F08ULL; }
	void restart();
};


// A NVS EM UM ARQUIVO POR CHAVE, PARA SOBREVIVER AO REINICIO
class Preferences{
  private:
	std::string space;
	std::string getPath(const char* key) const;

  public:
	bool begin(const char* name, bool = false){ space = name; return true; }
	void end(){}
	bool clear(){ return true; }
	bool remove(const char* key);
	bool isKey(const char* key);
	size_t putBytes(const char* key, const void* value, size_t size);
	size_t getBytes(const char* key, void* value, size_t size);
	size_t getBytesLength(const char* key);
	String getString(const char* key, const String& fallback = "");
	size_t putString(const char* key, const String& value){ return putBytes(key, value.c_str(), value.length() + 1); }
	size_t putUInt(const char* key, uint32_t value){ return putBytes(key, &value, sizeof(value)); }
	size_t putInt(const char* key, int32_t value){ return putBytes(key, &value, sizeof(value)); }
	size_t putBool(const char* key, bool value){ return putBytes(key, &value, sizeof(value)); }
	uint32_t getUInt(const char* key, uint32_t fallback = 0){ getBytes(key, &fallback, sizeof(fallback)); return fallback; }
	int32_t getInt(const char* key, int32_t fallback = 0){ getBytes(key, &fallback, sizeof(fallback)); return fallback; }
	bool getBool(const char* key, bool fallback = false){ getBytes(key, &fallback, sizeof(fallback)); return fallback; }
};


extern PtyPort Serial;
extern EspClass ESP;

#endif
