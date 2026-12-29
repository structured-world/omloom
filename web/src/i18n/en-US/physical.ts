export default {
  components: {
    UNSPECIFIED: 'unspecified',
    CHASSIS: 'chassis',
    TRANSCEIVER: 'transceiver',
    DISK: 'disk',
    POWER_SUPPLY: 'power supply',
    NETWORK_ADAPTER: 'network adapter',
    LINE_CARD: 'line card',
    DOCK: 'dock',
    ASSEMBLY: 'assembly'
  },
  assemblies: {
    UNSPECIFIED: 'Unknown',
    PASSIVE: 'Passive cable assembly',
    DAC: 'DAC, inseparable end modules',
    AOC: 'AOC, inseparable end modules'
  },
  channelsExample: 'For example: 1, 2, 3, 4',
  mating: {
    title: 'Declared mating interface',
    known: 'A sourced mating contract is known',
    hint: 'Use the same issuer, contract and revision for the two declared mates. This checks only that declaration, not signal compatibility or service health.',
    issuer: 'Contract issuer',
    contract: 'Interface contract',
    basis: 'Contract revision or source',
    side: 'Mating side',
    sides: {
      SIDE_A: 'side a',
      SIDE_B: 'side b',
      SELF_MATING: 'self mating'
    }
  },
  rack: {
    count: 'Enter a positive rack unit count and numbering range within uint32.',
    direction: 'Select the sourced rack numbering direction.',
    range: 'The rail grid exceeds the coordinate range.',
    unit: 'Enter a whole or half rack unit, for example 7 or 7.5.',
    height: 'Known positive equipment height is required.',
    outside: 'The equipment would extend outside the declared rack unit range.'
  },
  rules: {
    length: 'Enter a positive measurement in millimetres with at most three decimal places.',
    margin: 'Enter a nonnegative measurement in millimetres with at most three decimal places.',
    coordinate: 'Enter a measurement in millimetres with at most three decimal places.',
    tooLarge: 'The measurement exceeds the supported signed 64-bit micrometre range.',
    quantity: 'Enter a nonnegative integer or leave the quantity unknown.',
    quantityTooLarge: 'The physical quantity exceeds the supported range.',
    channels: 'Use at most {most} distinct channel numbers from 1 to {last}, separated by commas.'
  }
};
