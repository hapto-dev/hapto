#pragma once

// The generic JUCE adapter: a Hapto plugin, through the C interface hapto.h
// declares, as a juce::AudioProcessor. It holds no product's code. Every fact
// JUCE needs at build time comes from the plugin's generated settings (see
// HaptoJuce.cmake), and everything else from the plugin's table at run time.
//
// The contract with the plugin, in the order it runs:
//
//  1. The constructor creates the instance, lists its parameters to JUCE by
//     their keys, and starts the tick, about 60 times a second, on JUCE's
//     message thread. Which thread may make which call is hapto.h's to say
//     (HaptoPlugin). A plugin that cannot move between threads keeps the
//     constructing thread. JUCE's VST3 wrapper constructs on the thread the
//     host creates the plugin on. Where that is not the message thread,
//     every tick is refused and reported as a fault.
//  2. prepareToPlay activates it for the host's rate, block size and main
//     bus layout, and reports the latency the activation set. An Audio Units
//     host may call it off the message thread, so there the adapter sets
//     HAPTO_HOST_WAITS_FOR_MAIN for a plugin that cannot move.
//  3. processBlock hands each block over in place. The host's automation
//     reaches the plugin before it, through Parameter::setValue, which JUCE's
//     wrappers call on the audio thread; Hapto flushes denormals itself.
//     Through JUCE's VST3 wrapper, the host's controllers at one frame are put
//     in one order, whatever order the host's queues came in. A host's
//     bypass of a plugin that declares no bypass parameter reaches
//     processBlockBypassed, which delays the input by the reported latency,
//     so the host's compensation still lines it up, and asks the plugin's
//     reset as it starts, since the plugin misses the note-offs the host
//     sends meanwhile. A block of 0 samples
//     hands its MIDI over too, and the plugin keeps it for the next block,
//     as hapto.h says. JUCE's VST3 wrapper calls processBlock for a block of
//     0 samples only when the host passes buses, so a host's flush with no
//     buses never reaches the adapter: JUCE drops its MIDI, and for a plugin
//     that produces MIDI writes it back to the host as the plugin's output.
//  4. The tick calls idle; edits the plugin made reach the host from inside
//     it, through JUCE's parameter notifications. So do the values that the
//     host should show and not record, except through two of JUCE's wrappers.
//     The VST3 wrapper makes an edit of a notification that comes on the
//     message thread, and Cubase records it. So processBlock takes those
//     values from the plugin and notifies JUCE on the audio thread, and the
//     wrapper sends them to the host as the block's output parameter changes.
//     A host that gives the wrapper no list for them, or refuses one, isn't
//     told, because JUCE doesn't say so. The AAX wrapper makes an edit of
//     every notification, so Pro Tools isn't told of these values.
//  5. The destructor stops the tick, then destroys the instance. That ends
//     any gesture still open with JUCE; JUCE's VST3 wrapper has stopped
//     listening by then, so the ends keep JUCE's own count balanced rather
//     than reach the host.

#include <array>
#include <atomic>
#include <cstdint>
#include <vector>

#include <juce_audio_processors/juce_audio_processors.h>

#include "hapto.h"

namespace hapto
{

class PluginProcessor final : public juce::AudioProcessor,
                              private juce::Timer
{
public:
    PluginProcessor();
    ~PluginProcessor() override;

    // Message thread, and as Audio Units any thread but audio.
    void prepareToPlay (double sampleRate, int maximumExpectedSamplesPerBlock) override;
    void releaseResources() override;
    // Any thread: the next block resets first.
    void reset() override;
    bool isBusesLayoutSupported (const BusesLayout& layouts) const override;
    // Audio thread.
    void processBlock (juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midi) override;
    using juce::AudioProcessor::processBlock;
    void processBlockBypassed (juce::AudioBuffer<float>& buffer, juce::MidiBuffer& midi) override;
    using juce::AudioProcessor::processBlockBypassed;

    juce::AudioProcessorEditor* createEditor() override { return nullptr; }
    bool hasEditor() const override { return false; }

    const juce::String getName() const override { return JucePlugin_Name; }
    bool acceptsMidi() const override { return JucePlugin_WantsMidiInput != 0; }
    bool producesMidi() const override { return JucePlugin_ProducesMidiOutput != 0; }
    bool isMidiEffect() const override { return JucePlugin_IsMidiEffect != 0; }
    double getTailLengthSeconds() const override;

    // One program, none offered to choose. It takes the plugin's name, since
    // a VST3 host lists programs by name.
    int getNumPrograms() override { return 1; }
    int getCurrentProgram() override { return 0; }
    void setCurrentProgram (int) override {}
    const juce::String getProgramName (int) override { return JucePlugin_Name; }
    void changeProgramName (int, const juce::String&) override {}

    // Any thread but audio.
    void getStateInformation (juce::MemoryBlock& destination) override;
    void setStateInformation (const void* data, int sizeInBytes) override;

    // The plugin's own bypass parameter, when it declares one; JUCE's VST3
    // wrapper adds its own otherwise, as it does for any JUCE plugin.
    juce::AudioProcessorParameter* getBypassParameter() const override;

private:
    class Parameter;

    // The main buses, from the plugin's first layout.
    static BusesProperties busesOf (const HaptoPlugin& plugin);

    // Message thread: the tick.
    void timerCallback() override;

    // The plugin's callbacks, inside idle or the instance's destruction, on
    // the message thread. None may throw: they are called from Rust.
    static void onBeginEdit (void* context, std::uint32_t index) noexcept;
    static void onPerformEdit (void* context, std::uint32_t index, double normalized) noexcept;
    static void onShowValue (void* context, std::uint32_t index, double normalized) noexcept;
    static void onEndEdit (void* context, std::uint32_t index) noexcept;
    static void onRestart (void* context, std::uint32_t flags) noexcept;

    Parameter* parameterAt (std::uint32_t index) const noexcept;
    // Adds one packet the plugin sent, MIDI 1.0, to the host's buffer: a
    // SysEx once its last packet comes.
    void addMessage (juce::MidiBuffer& midi, const HaptoPacket& packet);
    void addSysEx (juce::MidiBuffer& midi, const HaptoPacket& packet);
    // Audio thread: orders the first `count` packets in, which came through
    // JUCE's VST3 wrapper, so that the controllers at one frame come before its
    // other messages and in an order that keeps a parameter number's parts
    // together.
    void rankControllers (std::uint32_t count) noexcept;
    // Whether `buffer` holds one of the rooms for MIDI out, by its storage.
    bool isOutRoom (const juce::MidiBuffer& buffer) const noexcept;

    // Message thread: tells the host of the plugin's latency, and the
    // bypassed path of the delay it then keeps.
    void reportLatency();

    const HaptoPlugin& plugin_;
    // Null when the plugin was built against another version of hapto.h, or
    // refused to start: the processor then plays silence.
    HaptoInstance* instance_ = nullptr;
    // In the plugin's order; owned by the AudioProcessor.
    std::vector<Parameter*> parameters_;
    Parameter* bypass_ = nullptr;
    // Room for a value of every parameter that the host should show and not
    // record. Used only through JUCE's VST3 wrapper, on the audio thread.
    std::vector<HaptoShown> shown_;

    // The bypassed path's delay line, one channel per bus channel, as long as
    // the latency prepareToPlay last reported; allocated there, used only on
    // the audio thread. A latency that grows later is delayed by at most
    // that, until the next prepareToPlay.
    juce::AudioBuffer<float> bypassDelay_;
    int bypassPosition_ = 0;
    // The block's MIDI as the C interface carries it, sized in prepareToPlay
    // so a block allocates nothing: the host's messages as packets in, the
    // plugin's packets out, and a SysEx the plugin sends, joined again.
    std::vector<HaptoPacket> midiIn_;
    std::vector<HaptoPacket> midiOut_;
    std::vector<juce::uint8> sysexOut_;
    // The SysEx being joined: its group, -1 for none, and whether it outgrew
    // its room and is dropped.
    int sysexGroup_ = -1;
    bool sysexOverflow_ = false;
    // The groups whose SysEx was dropped part way, a bit each: the rest of it
    // passes unread, to its end.
    std::uint16_t sysexSkipping_ = 0;
    // A packet in through JUCE's VST3 wrapper with its place among those at
    // its frame, for rankControllers to sort by. Sized in prepareToPlay.
    struct Ranked
    {
        std::uint64_t key;
        HaptoPacket packet;
    };
    std::vector<Ranked> ranked_;
    // Two rooms for a block's MIDI out in a MidiBuffer, made in
    // prepareToPlay, and each one's storage, which swapWith moves with it. A
    // host's buffer that holds neither swaps in one still held here, so
    // writing the plugin's MIDI into it allocates nothing. JUCE's AU v2
    // wrapper hands processBlock each of two buffers of its own in turn,
    // which then both hold a room after two blocks.
    std::array<juce::MidiBuffer, 2> outRooms_;
    std::array<const juce::uint8*, 2> outRoomStorage_ {};

    // Whether the last block was bypassed, so a bypass that starts clears
    // the delay line instead of replaying the end of the last one. Audio
    // thread only.
    bool bypassing_ = false;
    // The latency the host was last told, for the audio thread.
    std::atomic<int> bypassLatency_ { 0 };

    JUCE_DECLARE_NON_COPYABLE_WITH_LEAK_DETECTOR (PluginProcessor)
};

} // namespace hapto
